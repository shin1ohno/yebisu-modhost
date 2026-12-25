# yebisu-window: herdr-app with its windows on an iPad

`yebisu-window` is the official herdr-app, built from its unmodified source with
two of its dependencies replaced. Its windows are painted as data for a client
over a Unix socket instead of on the host's screen; the client is yebisu on the
iPad. Everything else, layouts, mods, terminals, commands, is the same program:
`yebisu-window do …`, `status` and `ls` work as in herdr-app.

The contract with the client is docs/remote-scene.md in yebisu.

| Here | What it is |
| -- | -- |
| `herdr-app/` | git submodule of herdrdev/herdr-app, pinned; its own submodule is ghostty |
| `platform/` | `gpui-pre-platform` 0.3.14 with one change: `YEBISU_REMOTE` selects the remote windows |
| `remote-window/` | the remote windows, `yebisu-remote-window`; written here |
| `patches/gpui-pre.patch` | what a frame also tells: where a finger can act and which text is where |
| `.cargo/config.toml` | the replacements, as Cargo patches above the submodule |
| `herdr-app.lock` | herdr-app's `Cargo.lock` with the replaced packages |
| `Cargo.toml`, `Cargo.lock` | a workspace for the tests and lints of `platform` and `remote-window` |
| `dev/translate-c/` | a stand-in for machines that cannot reach codeberg.org |
| `../crates/yebisu-shim` | the program that stands in for `open`, `pbcopy`, `notify-send` … |

## Build

```sh
git submodule update --init --recursive host/herdr-app
host/build.py              # host/target/yebisu-window, shims and defaults
host/build.py test         # tests of remote-window
host/build.py clippy
host/smoke.py              # runs it without a display, see "CI and smoke.py"
```

It needs what herdr-app needs: Rust (the pinned toolchain comes by itself), Zig
0.16 as `zig` or in `ZIG`, libclang, and on Linux the packages of
`.github/workflows/ci.yml`. A checkout of yebisu has to lie next to this
repository, see "The wire crate".

`build.py` never writes into the submodule. It refuses to build when the
submodule is not at the pinned commit or was changed. Then it mirrors the tracked
files into `target/source/herdr-app`, puts `herdr-app.lock` in the place of
`Cargo.lock`, writes the patched `gpui-pre` next to it, and runs Cargo there.
Only files that differ are written, so builds are incremental.

**Without codeberg.org.** ghostty's build fetches the Zig package translate-c
from codeberg.org. Where that host cannot be reached, `--stand-in` builds with
`dev/translate-c`, which offers the same functions on Zig's own translation step.
It is used in the build copy only and is meant for development: release builds
should not have it.

**The wire crate.** `yebisu-scene-wire` lives in yebisu and is not on its main
branch yet, so the last section of `.cargo/config.toml` takes it from the
checkout next to this repository (`../yebisu`). CI puts there the commit that `rev`
in `remote-window/Cargo.toml` names, and refuses another one than that in
`crates/yebisu-serve/Cargo.toml`: the window and `serve` pass the same wire on. So a
change of the wire needs its commit in both files. When the wire is on main:

1. write that commit into `rev` in `remote-window/Cargo.toml`;
2. delete the last section of `.cargo/config.toml`;
3. run `host/build.py lock` and commit both lock files, which then name the
   commit.

From then on the checkout is not needed and every build uses the same wire. A
change of the wire goes to yebisu first, then its commit comes here in the same
three steps. Set `CARGO_NET_GIT_FETCH_WITH_CLI=true` if Cargo cannot sign in to
GitHub by itself.

**CI and `smoke.py`.** The job `window` of `.github/workflows/ci.yml` does all this
on Linux and macOS, from the submodule and without the stand-in, whenever something
here, in `crates/yebisu-shim` or in the workflow is new to it, or when the workflow is
started by hand. Then `smoke.py` runs the program without a display, first alone and
then under `yebisu-modhost serve` with Herdr's core, looks at it with
`remote-window/examples/probe.rs`, and checks the shims, that Herdr saves when it is
ended, and that a terminal outlives the window. With `--service`, on macOS, launchd
runs it too. It installs into `HOME` and ends the core there, so run it with a home
that is thrown away.

**Another herdr-app.** Check out the new commit in `host/herdr-app`, run
`build.py lock`, and `build.py test`. If `patches/gpui-pre.patch` no longer
applies, port it: it has a mark (`YEBISU`) at each place.

## Run

`yebisu-modhost serve` runs it ([yebisu-serve](../crates/yebisu-serve/README.md)). By
hand:

```sh
YEBISU_REMOTE=/path/to/socket \
PATH=/path/to/shims:$PATH \
HERDR_APP_HOME=$HOME/.config/herdr-app-ipad HERDR_APP_NO_UPDATE=1 \
host/target/yebisu-window
```

The socket is made anew with mode 0600. Its path must be shorter than 104 bytes
on macOS and 108 on Linux. `DISPLAY` and `WAYLAND_DISPLAY` should be unset. If
the socket cannot be made the program says why and exits with 1.

Only a bare launch looks at `YEBISU_REMOTE`. `yebisu-window check …`, `do …` and
the others work beside a running window, also when a mod runs them.

Without a client every window is hidden and inactive and paints nothing. Mods'
timers and the terminals go on.

## The shims

Mods run programs that act on the screen, the clipboard or the speakers of the
host, where nobody sits. `target/shims` first on `PATH` replaces them. A shim
finds the socket in `YEBISU_REQUESTS` or, if that is not set, in `YEBISU_REMOTE`,
which every child of the window inherits. It sends one JSON line and gets one
back (`remote-window/src/requests.rs`). When no client is attached, or for
something the iPad cannot do, the real program runs instead, with the same
arguments and input; if there is none, the shim says so and exits with 127.

| Program | Goes to the iPad |
| -- | -- |
| `open`, `xdg-open` | URLs and files, `open -R` as "show in its folder". `open -a App` without a target is the host's |
| `pbcopy`, `wl-copy`, `xclip`, `xsel` | text and pictures. X11's primary selection stays on the host, where the app can paste it |
| `pbpaste`, `wl-paste`, `xclip -o`, `xsel -o` | text, after the person agreed. Pictures are not asked for |
| `notify-send`, `terminal-notifier` | title, text and a tag to replace or remove it. Buttons, `-open` and `-execute` do nothing |
| `osascript` | a script of `display notification` and `set the clipboard to` with what usually stands around them (`on run argv`, `tell application`, `try`, `delay`, `set x to`); any other script is the host's as a whole |
| `afplay`, `aplay`, `paplay` | the file. The program runs as long as the sound; stopping it stops the sound |

A program that is called by its full path (`/usr/bin/open`) is not replaced. Nor, on
macOS, is one that a login shell runs (`sh -lc 'open …'`): `/etc/profile` there puts
the system's folders before the shims.

## Tools and test campaigns

A client whose first byte is `{` speaks JSON lines instead of the wire; see the
head of `remote-window/src/debug.rs`. What it gets went through the encoder and
the decoder of the wire first. While such a tool is attached the app also reads
the clipboard folder of the campaign's own stand-ins
(`remote-window/src/campaign.rs`).
