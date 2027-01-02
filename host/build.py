#!/usr/bin/env python3
"""Builds yebisu-window: the unmodified herdr-app with two dependencies replaced.

  build.py [build]      target/window/herdr-app, which is also target/yebisu-window,
                        target/shims and target/defaults
  build.py shims        only target/shims
  build.py defaults     only target/defaults, Herdr's own layouts, mods and keys
  build.py test         the tests of remote-window
  build.py clippy       lints of remote-window and platform
  build.py lock         writes both lock files anew after a change of dependencies
  build.py prepare      only the build copies below target/source
  build.py cargo ...    any cargo command in the build copy

Everything happens in build copies below target/source, so the submodule stays
as its authors published it. See README.md.

  --stand-in            where codeberg.org cannot be reached: builds ghostty with
                        dev/translate-c in place of the translate-c package
"""
import filecmp
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

HOST = Path(__file__).resolve().parent
APP = HOST / "herdr-app"
TARGET = HOST / "target"
APP_COPY = TARGET / "source" / "herdr-app"
GPUI_COPY = TARGET / "source" / "gpui-pre"
# herdr-app's Cargo.lock with the replaced packages; Cargo.lock beside it is
# that of the tests.
LOCK = HOST / "herdr-app.lock"
PATCH = HOST / "patches" / "gpui-pre.patch"
MIN_FREE = 6 << 30
# As in herdr-app's Cargo.toml: otherwise macOS needs Xcode's Metal compiler.
FEATURES = ("--features", "gpui-pre-platform/runtime_shaders")
# Programs that crates/yebisu-shim stands in for; its tests compare the names.
SHIMS = (
    "afplay", "aplay", "notify-send", "open", "osascript", "paplay", "pbcopy", "pbpaste",
    "terminal-notifier", "wl-copy", "wl-paste", "xclip", "xdg-open", "xsel",
)


class BuildError(Exception):
    pass


def output(*command, cwd=HOST):
    return subprocess.run(command, cwd=cwd, check=True, capture_output=True, text=True).stdout


def check_submodule():
    """The build is only what it says when the submodule is the pinned commit, unchanged."""
    if not (APP / "Cargo.toml").exists() or not (APP / "vendor/ghostty/build.zig").exists():
        raise BuildError("run: git submodule update --init --recursive host/herdr-app")
    pinned = output("git", "ls-files", "--stage", "herdr-app").split()[1]
    head = output("git", "rev-parse", "HEAD", cwd=APP).strip()
    if head != pinned:
        raise BuildError(f"host/herdr-app is at {head}, the pinned commit is {pinned}")
    changed = output("git", "status", "--porcelain", cwd=APP)
    if changed:
        raise BuildError(f"host/herdr-app was changed:\n{changed}")


def tracked(folder):
    names = output("git", "ls-files", "-z", "--recurse-submodules", cwd=folder)
    return [name for name in names.split("\0") if name]


def same(source, copy):
    if copy.is_symlink() or source.is_symlink():
        both = copy.is_symlink() and source.is_symlink()
        return both and os.readlink(source) == os.readlink(copy)
    return copy.is_file() and filecmp.cmp(source, copy, shallow=False)


def mirror(source, names, copy, replaced):
    """Makes `copy` hold exactly `names` of `source`, or their `replaced` contents.

    Only what differs is written: cargo and zig build again what is newer."""
    wanted = {name: replaced.get(name, source / name) for name in names}
    wanted.update(replaced)
    for name, origin in wanted.items():
        target = copy / name
        if same(origin, target):
            continue
        target.parent.mkdir(parents=True, exist_ok=True)
        target.unlink(missing_ok=True)
        shutil.copy(origin, target, follow_symlinks=False)
        if not target.is_symlink():
            os.utime(target)
    # What a build put there, like zig's packages, stays.
    listing = copy.with_name(copy.name + ".list")
    before = listing.read_text().split("\0") if listing.exists() else []
    for name in set(before) - set(wanted) - {""}:
        (copy / name).unlink(missing_ok=True)
    listing.write_text("\0".join(wanted))


def patched_gpui():
    """gpui-pre as herdr-app vendors it, plus the notes patch."""
    names = output("git", "ls-files", "-z", "vendor/gpui-pre", cwd=APP).split("\0")
    prefix = "vendor/gpui-pre/"
    names = [name.removeprefix(prefix) for name in names if name]
    lines = PATCH.read_text().splitlines()
    touched = [line.removeprefix("+++ b/") for line in lines if line.startswith("+++ b/")]
    scratch = TARGET / "source" / "patched"
    shutil.rmtree(scratch, ignore_errors=True)
    for name in touched:
        (scratch / name).parent.mkdir(parents=True, exist_ok=True)
        shutil.copy(APP / prefix / name, scratch / name)
    # Outside of a repository `git apply` patches plain files.
    env = {**os.environ, "GIT_CEILING_DIRECTORIES": str(scratch.parent)}
    subprocess.run(["git", "apply", str(PATCH)], cwd=scratch, env=env, check=True)
    mirror(APP / prefix, names, GPUI_COPY, {name: scratch / name for name in touched})
    shutil.rmtree(scratch)


def stand_in():
    """ghostty's translate-c wrapper with a package that needs no download."""
    folder = "vendor/ghostty/pkg/translate-c/"
    lines = (APP / folder / "build.zig.zon").read_text().splitlines(keepends=True)
    start = next(i for i, line in enumerate(lines) if ".translate_c = .{" in line)
    end = next(i for i in range(start, len(lines)) if lines[i].strip() == "},")
    lines[start : end + 1] = ['        .translate_c = .{ .path = "stand-in" },\n']
    zon = TARGET / "source" / "translate-c.zon"
    zon.parent.mkdir(parents=True, exist_ok=True)
    zon.write_text("".join(lines))
    files = {folder + "build.zig.zon": zon}
    for file in ("build.zig", "build.zig.zon"):
        files[f"{folder}stand-in/{file}"] = HOST / "dev" / "translate-c" / file
    return files


def prepare(use_stand_in):
    check_submodule()
    replaced = {"Cargo.lock": LOCK}
    if use_stand_in:
        replaced.update(stand_in())
    mirror(APP, tracked(APP), APP_COPY, replaced)
    patched_gpui()


def lock():
    """Cargo looks at the wire's revision in its repository although the config
    replaces it, and only the checkout next to this one may have it yet."""
    wire = HOST.parent.parent / "yebisu" / ".git"
    git = {
        "CARGO_NET_GIT_FETCH_WITH_CLI": "true",
        "GIT_CONFIG_COUNT": "1",
        "GIT_CONFIG_KEY_0": f"url.{wire}.insteadOf",
        "GIT_CONFIG_VALUE_0": "https://github.com/shin1ohno/yebisu",
    }
    shutil.copy(LOCK, HOST / "Cargo.lock")
    for folder in (APP_COPY, HOST):
        cargo("metadata", "--format-version", "1", cwd=folder,
              env=git if wire.exists() else {}, stdout=subprocess.DEVNULL)
    shutil.copy(APP_COPY / "Cargo.lock", LOCK)


def cargo(*arguments, cwd=APP_COPY, env={}, **options):
    TARGET.mkdir(exist_ok=True)
    free = shutil.disk_usage(TARGET).free
    if free < MIN_FREE:
        raise BuildError(f"only {free >> 30} GiB free; a build needs {MIN_FREE >> 30}")
    env = {**os.environ, **env}
    subprocess.run(["cargo", *arguments], cwd=cwd, check=True, env=env, **options)


def install(built, program):
    """A running program cannot be written to, but its name can go to a new file."""
    fresh = program.with_name(program.name + ".new")
    shutil.copy(TARGET / "cargo" / "release" / built, fresh)
    fresh.replace(program)


def build():
    commit = output("git", "rev-parse", "--short", "HEAD", cwd=APP).strip()
    manifest = (APP / "Cargo.toml").read_text()
    version = re.search(r'^version = "(.*)"$', manifest, re.MULTILINE).group(1)
    cargo("build", "--locked", "--release", "--bin", "herdr-app",
          env={"YEBISU_HERDR_VERSION": f"{version} ({commit})"})
    # Under Herdr's name for `serve`, see README.md, and under its own.
    named = TARGET / "window" / "herdr-app"
    named.parent.mkdir(exist_ok=True)
    install("herdr-app", named)
    fresh = TARGET / "yebisu-window.new"
    fresh.unlink(missing_ok=True)
    fresh.hardlink_to(named)
    fresh.replace(TARGET / "yebisu-window")
    copy_defaults()
    build_shims()
    print(TARGET / "yebisu-window")


def copy_defaults():
    """What the gallery's placement compares with, of the same commit as the window."""
    check_submodule()
    prefix = "defaults/"
    names = [name.removeprefix(prefix) for name in tracked(APP) if name.startswith(prefix)]
    mirror(APP / prefix, names, TARGET / "defaults", {})


def build_shims():
    cargo("build", "--locked", "--release", "-p", "yebisu-shim", "--target-dir",
          str(TARGET / "cargo"), cwd=HOST.parent)
    shims = TARGET / "shims"
    shims.mkdir(exist_ok=True)
    install("yebisu-shim", TARGET / "yebisu-shim")
    for name in SHIMS:
        (shims / name).unlink(missing_ok=True)
        (shims / name).symlink_to("../yebisu-shim")


def main(arguments):
    use_stand_in = "--stand-in" in arguments
    arguments = [argument for argument in arguments if argument != "--stand-in"]
    command, *rest = arguments or ["build"]
    if command == "lock":
        shutil.copy(APP / "Cargo.lock", LOCK)
    if command in ("build", "test", "clippy", "lock", "prepare", "cargo"):
        prepare(use_stand_in)
    if command == "build" and not rest:
        build()
    elif command == "shims" and not rest:
        build_shims()
    elif command == "defaults" and not rest:
        copy_defaults()
    elif command == "test":
        cargo("test", "--locked", "--release", *FEATURES, *rest, cwd=HOST)
    elif command == "clippy":
        cargo("clippy", "--locked", "--release", "--all-targets", "--no-deps", *FEATURES, *rest,
              "--", "-D", "warnings", cwd=HOST)
    elif command == "lock" and not rest:
        lock()
    elif command == "cargo":
        cargo(*rest)
    elif command != "prepare" or rest:
        raise BuildError(__doc__)


if __name__ == "__main__":
    try:
        main(sys.argv[1:])
    except BuildError as error:
        sys.exit(f"build.py: {error}")
    except subprocess.CalledProcessError as error:
        sys.exit(error.stderr or error.returncode)
