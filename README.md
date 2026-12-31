# Severending

A co-op phone game for one to four players. Tiny samurai with enormous swords are stuck in a lantern fair with zombies that
cannot be killed. Every cut makes two problems out of one: the legs still kick, the arms still swing, and even
the fingers have a go. Last five minutes together, until dawn.

Android (arm64, Android 8 or later; Bluetooth play needs Android 10), played in landscape. No accounts, no internet, no
adverts: up to four phones find each other over the same Wi-Fi or a hotspot, or two over Bluetooth.

## Playing

| Left thumb | Right thumb |
|---|---|
| Drag anywhere to run | Swipe left or right: sweep |
| | Swipe diagonally: chop down or rise up, to that side |
| | Swipe up: jump over low attacks |
| | Swipe down: roll under high ones |
| | Draw a circle: spin |

Settings swap the hands over.

- Three diamonds are your balance. Lose them all and you are down until your partner stands by you to help you up.
- **A night** is five minutes in three acts: a few walkers, then sprinters and processions, then everything. When a new act
  begins, everybody standing gets one diamond back.
- The first zombie comes the moment you can move. For the first twelve seconds an arrow shows you where, as long as none is on your screen.
- What you cut stays, and so does its zombie. When the fair gets crowded, halves of the same zombie find each other again and
  get up; when it gets too crowded, an arm or a hand that has lain about for long crumbles to dust.
- **The Lobber** comes after the first minute, at the fair and in the Bathhouse. It picks up arms and hands that lie about and
  throws them at where you stand: walk out of the circle, or hit it while its hands are full. Rolling and jumping do not help.
- **Four stalls** lean over the ways in. Cut one down and it blocks its gap for nine seconds, then stands up again.
- The score is time alive, 10 points a second. After the first minute a bell may ring and light up a passage: get
  everybody through it in time for 40 more.
- The clock counts down to dawn. The sky brightens over the last thirty seconds; then the bell rings, the sun is up and every zombie
  crumbles to ash. Or the night ends when nobody is left standing. Three lanterns: for lasting it, for nobody having been
  pulled up (alone: for two diamonds left), and for 3280 points.
- Lasting one night opens **Endless**: no dawn, as long as you can.
- **Practice alone** is the same game for one.

## Building

Rust (stable), the Android SDK and NDK, and `cargo-ndk`. No Gradle.

```sh
tools/build-apk.sh            # the APK, in ~/.cache/severending-android/out
DIAG=1 tools/build-apk.sh     # the same, but it listens to launch arguments
TRYOUT=1 tools/build-apk.sh   # the Try-out: an app of its own beside the normal one, for one player
cargo run --release           # on a Linux desktop, with the keys below
cargo run --release -- --tryout   # the Try-out there
cargo test --workspace
```

Desktop keys: WASD or arrows to run; J and L sweep, U and O rise, N and `.` chop; I jumps, K rolls, Q and E spin.

The APK is signed with a release key at `~/.severending-release/severending.keystore` if there is one, else with the machine's
Android debug key, `~/.android/debug.keystore`. `KEYSTORE`, `KEYSTORE_PASS` and `KEY_ALIAS` name another. The script never makes a
key; without any, this makes the debug key as Android's own tools do:

```sh
keytool -genkeypair -keystore ~/.android/debug.keystore -storepass android -keypass android -alias androiddebugkey \
  -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
```

Android only updates an app that was signed with the same key. Another machine has another debug key: there the old app has to
be uninstalled first, and its scores go with it.

Every new version that goes on a device gets a number of its own: `docs/versions.md`, with the exceptions so far. The script refuses
one that is taken, unless `AGAIN=1` asks for the same version once more.

The models are made by Blender scripts in `art/` and checked in as GLB files, so Blender is only needed to change them:
`art/build.sh` for the characters, `art/arena/build.sh` for the places. Both write the `.blend` files as well, which are not
checked in.

## Releases

Builds are on the [GitHub releases](https://github.com/decented/severending/releases) page and on Zapstore, both the same APK.

1. Raise the number in `Cargo.toml` and merge it. Run the tests.
2. `tools/build-apk.sh` from that commit, on the computer that has the release key at `~/.severending-release/severending.keystore`.
   Check the certificate with `apksigner verify --print-certs`: its SHA-256 is
   `da361a38fa597714045d1ea3b94fa3f17fff1acc5681132c1bcd885b30afa2df`. Android takes no update signed with another key, so
   keep a backup of it.
3. Tag the commit `v<number>` and attach the APK to a GitHub release.
4. Copy the APK to `severending.apk` in this folder (git ignores it), then `zsp check` and `zsp publish`, which read `zapstore.yaml`. `zapstore/icon.png` is the launcher icon in one layer.
5. Add the number and its commit to `docs/versions.md`.

Copies from before this key (0.1.0, 0.2.0 and the first 0.3.0) have to be uninstalled first, and their scores go with them.

## Finding your way around

| | |
|---|---|
| `crates/sev-sim` | The rules, at 60 steps a second. Same inputs and seed, same run. No clock, no graphics |
| `crates/sev-net` | Sessions of up to four phones over any packet link: snapshots, prediction, dropping out and coming back |
| `crates/sev-render` | The renderer, on wgpu |
| `crates/sev-stage` | Animation, camera and effects: turns what the rules say into something to look at |
| `crates/sev-audio` | Every sound and the music, from recordings; `assets/SOURCES.tsv` lists where each came from |
| `app` | Touch, menus, settings, Wi-Fi and Bluetooth, Android and desktop shells |
| `docs/SPEC.md` | How it all fits together, and the numbers |
| `docs/versions.md` | Every version that has been on a device |

## Testing it

`cargo test --workspace` runs everything and takes a while. The game is not finished, and 6 tests in `sev-net` are known to fail. They mark open
points of games over a connection and are left as they are until those are settled:

- `a_bump_hardly_puts_anybody_right_over_good_wifi`, `a_bump_hardly_puts_anybody_right_over_bluetooth`,
  `only_what_the_host_decides_puts_the_own_samurai_right`, `whoever_joined_hears_of_their_own_bumps_at_once_and_only_once`: whoever joined is now and
  then put right a little after bumping into a zombie
- `two_seconds_after_a_change_both_see_the_same`: on bad Wi-Fi a piece can be missing for two pictures
- `a_runner_going_by_hurts_the_guest_only_if_it_touches`: on a poor Bluetooth connection word of a hit can come late

Some tests play a few of very many possible nights. With `SEV_NIGHTS=1000`, `a_competent_player_is_never_left_alone` finds a few odd ones, as in 0.3.0.

`severending --help` lists the switches. On a phone they work in `DIAG` builds:

```sh
adb shell "am start -n org.decented.severending/.SeverendingActivity --es args '--stress --bot --fps'"
```

`--host` on one device and `--join-first` on another put them in the same room; `--stress` on the host gives the busiest
scene: two samurai, 60 pieces that soon become more, an open passage and mostly a rescue. Results are in `docs/measurements`.

## Limits worth knowing

- Wi-Fi play is not encrypted. Play on networks you trust.
- If the app is closed during a game, that phone cannot get back into that game. It waits and gets in at the next break.
  A dropped connection can come back, for ten seconds.
- If the app is closed suddenly in a full room before the game starts and opened again at once, it says that the room is
  full. After ten seconds it gets in.
- If every phone but the one that opened the room loses touch just before the end of a game, and that one presses Play again
  before any is back, they come back to the room without their results. That game is then not kept on them.
- A joined phone does not keep a game that ends while it has been in another app for more than a minute, or if the one who opened the
  room leaves within a second of the end.
- Somebody on your own Wi-Fi who wants to be a nuisance can keep your room out of the list of rooms. They cannot get into
  your game or stop it that way. Play over Bluetooth, or on another Wi-Fi.
- Whoever joins has to dodge a charging zombie about a seventh of a second earlier than the one who opened the room.
- On a poor connection, over Wi-Fi or Bluetooth, a hit on somebody who joined can come too late to dodge. In our simulated fights
  that happened a little more often in 0.4.0 than in 0.3.0. Move closer together.
- On a very poor Bluetooth connection, an arm that was thrown can jump for a moment on the phone that joined, after it has landed or
  when the throw is broken off. It hurts nobody then.
- Whoever opens the room runs the game for everybody, and the other phones believe it, in their records as well. With a changed app
  somebody could give those who join all three lanterns and the best possible night after a moment in the game, and in Endless any time
  and any score. That would stay in their records. Join rooms of people you know, over Bluetooth as well.
- What you win in somebody else's room is normally kept if your phone was in the running game and gets its results, even if it missed the
  beginning or had already shown that the game was broken off. If you were on your way back to the room by then, it still counts if
  the same game goes on within fifteen seconds. If your phone lost touch just before every stretch of play and was only back for the
  results, nothing is kept.
- A finished night can be lost all the same. You lose touch shortly before its end and tap "Back to the room" just as your phone is let
  in again. If that tap only reaches the one who opened the room once the night is over, your phone goes to the room instead of the
  results, and nothing of that night is kept. The same can happen if you tap it only when the others have finished, or if you are in
  another app for a moment when the results come and the next game begins at once.
- With three or four players, the points of a night you have won can be kept without its lanterns. That can happen if the others stop
  hearing your phone just before the bell, while it still hears them, and you press Play again before it is back. If it was your first
  lantern there, Endless stays closed until you win another night. If your connection was bad at the end, wait at the results until the
  lanterns are there.
- The results screen can say "A new best score", "Your longest yet" or "Your best night yet" of a game that is not kept, because your
  phone was not in it while it ran. What counts is the best shown on the first page.
- The first two of these three were found by reading the program. Nobody has seen them happen, and how often they do is not known. By
  reading, 0.3.0 has them too; the wrong words are new in 0.4.0. All three are to be put right in a later version.
- Whoever opens the room gets a new night with every choice of place or mode, even if they pick the same again. Only `--seed` on the
  command line repeats a night. If the same seed, place and mode come twice, a phone that joined cannot tell the two games apart.
  Whoever gave up the first and is let into the second may then keep the results of the second without having played in it. And if
  the app was in the background for the countdown of the second, a new best there may not be kept.
- If you are wedged in by zombies and there is no room near by, you are put aside by up to a pace and a half at once. That is rare.
- In very rare cases a torso that is struck hard gets almost a metre in its first moment, a little further than it should. In 1,008 made-up nights
  each that was seen 6 times in 0.4.0 and not in 0.5.0, whose rules for it are the same. That is not a rate for real play.
- What you win in somebody else's room is lost if your phone does not hear how that game ended before the next one is over.
- 0.4.0 and 0.5.0 are meant to share a game, but that has not been tried with the released 0.5.0. The phone that opened the room runs the night for both, so with 0.4.0 there the first zombie comes
  two seconds later, and a phone with 0.4.0 shows neither the arrow nor the ash. No older version can join either of them.
- 0.5.0 has been tested with simulated games on a computer only. Nobody has played it by hand yet, on a phone or with two real devices.

MIT licence. The music and sounds are by Decented under CC BY 4.0, made from CC0 recordings: see
`crates/sev-audio/assets/LICENCE.md`. Fonts are under the SIL Open Font Licence, next to their files.
