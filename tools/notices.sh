#!/usr/bin/env bash
#
# Write every licence text for what is really in the Android build into app/assets/licences.txt, which the app
# shows from its credits. Run it after any change of dependencies, before building. It fails if a library has
# no licence text.
#
# Optional environment: STANDARD_DIR (standard licence texts), CARGO_TARGET_DIR, ANDROID_NDK_HOME (for libc++'s licence), OUT, TARGET.

set -euo pipefail

REPO="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="${TARGET:-aarch64-linux-android}"
export OUT="${OUT:-$REPO/app/assets/licences.txt}"
SDK="${ANDROID_HOME:-$HOME/Android/Sdk}"
export NDK="${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* 2>/dev/null | sort -V | tail -1)}"
export REPO

cd "$REPO"
TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
# What is linked: normal dependencies for the phone, without build tools and macros.
cargo tree --offline -p severending --target "$TARGET" -e normal,no-proc-macro --prefix none --format '{p}' >"$TMP/tree"
cargo metadata --offline --format-version 1 --filter-platform "$TARGET" >"$TMP/meta"

python3 -I - "$TMP/tree" "$TMP/meta" <<'PY'
import glob, json, os, re, sys

repo, ndk, out = os.environ["REPO"], os.environ["NDK"], os.environ["OUT"]

def read(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        return f.read().replace("\r\n", "\n").replace("\f", "").strip("\n")

linked = set()
for line in open(sys.argv[1]):
    m = re.match(r"^(\S+) v(\S+)", line)
    if m:
        linked.add((m[1], m[2]))
packages = {(p["name"], p["version"]): p for p in json.load(open(sys.argv[2]))["packages"]}

# Texts to fall back on when a library names a licence and ships no copy of it.
common = os.environ.get("STANDARD_DIR", "/usr/share/common-licenses")
STANDARD = {n: os.path.join(common, n) for n in ("Apache-2.0", "CC0-1.0")}
FILES = re.compile(r"^(licen[cs]e|copying|copyright|notice|unlicense)", re.I)

own, libraries, texts, missing = [], [], {}, []

def add(who, body):
    key = " ".join(body.split())
    texts.setdefault(key, (body, []))[1].append(who)

for key in sorted(linked):
    p = packages.get(key)
    if p is None:
        missing.append("%s %s: not in cargo's metadata" % key)
        continue
    if p["source"] is None:
        continue  # our own crates
    who = "%s %s" % key
    root = os.path.dirname(p["manifest_path"])
    found = sorted(f for f in glob.glob(os.path.join(root, "*")) if os.path.isfile(f) and FILES.match(os.path.basename(f)))
    if p.get("license_file"):
        named = os.path.normpath(os.path.join(root, p["license_file"]))
        if named not in found:
            found.append(named)
    if key[0] == "epaint_default_fonts":
        fonts = sorted(glob.glob(os.path.join(root, "fonts", "*.txt")))
        for f in fonts:
            add("%s (%s)" % (who, os.path.basename(f)), read(f))
        if not fonts:
            missing.append(who + ": the fonts' licences")
    licence = p.get("license") or "see its own text"
    if not found:
        choice = next((n for n in ("Apache-2.0", "CC0-1.0") if n in licence and os.path.isfile(STANDARD[n])), None)
        if choice:
            add(who, read(STANDARD[choice]))
            licence += " (used under %s)" % choice
        else:
            missing.append("%s [%s]" % (who, licence))
    for f in found:
        body = read(f)
        if body:
            add(who, body)
    authors = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p.get("authors", []))
    libraries.append("%s: %s%s" % (who, licence, "\nby " + authors if authors else ""))

# The game itself, and its music and sound.
for name, path, licence in (("Severending", "LICENSE", "MIT"),
                            ("Music and sound of Severending", "crates/sev-audio/assets/CC-BY-4.0.txt", "CC-BY-4.0, https://creativecommons.org/licenses/by/4.0/")):
    f = os.path.join(repo, path)
    if os.path.isfile(f):
        own.append(name + ": " + licence + "\nby Decented")
        add(name, read(f))
    else:
        missing.append(name)

# What is in the app and is not a crate.
for name, path in (("Lilita One (font)", "lilita-one"), ("Exo 2 (font)", "exo2")):
    f = os.path.join(repo, "app/assets/fonts", path, "OFL.txt")
    if os.path.isfile(f):
        libraries.append(name + ": OFL-1.1")
        add(name, read(f))
    else:
        missing.append(name)

llvm = glob.glob(os.path.join(ndk, "toolchains/llvm/prebuilt/*/NOTICE")) if ndk else []
body = read(llvm[0]) if llvm else ""
start = body.find("The LLVM Project is under the Apache License v2.0 with LLVM Exceptions")
if start >= 0:
    end = body.find("The LLVM Project is under", start + 40)
    libraries.append("libc++ and libc++abi (C++ runtime): Apache-2.0 WITH LLVM-exception")
    add("libc++ and libc++abi", body[start:end if end > 0 else None].strip("\n"))
else:
    missing.append("libc++ (no NDK notice found; set ANDROID_NDK_HOME)")

libraries.append("Oboe (C++, inside oboe-sys): Apache-2.0")
libraries.append("Rust standard library: MIT OR Apache-2.0 (used under Apache-2.0)")
if os.path.isfile(STANDARD["Apache-2.0"]):
    add("Oboe, Rust standard library", read(STANDARD["Apache-2.0"]))
else:
    missing.append("Apache-2.0 text")

if missing:
    sys.exit("No licence text for:\n  " + "\n  ".join(missing))

rule = "-" * 40
parts = ["Licences", "", "\n".join(own), "", "The game uses the work of others, each under its own licence.", ""]
parts += ["\n".join(libraries)]
for body, who in sorted(texts.values(), key=lambda t: t[1]):
    parts += ["", rule, "For: " + ", ".join(sorted(set(who))), rule, "", body]
with open(out, "w", encoding="utf-8") as f:
    f.write("\n".join(parts) + "\n")
print("wrote %s: %d libraries, %d texts, %d KB" % (out, len(libraries), len(texts), os.path.getsize(out) // 1024))
PY
