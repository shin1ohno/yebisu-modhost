# yebisu-serve: the resident program

`yebisu-modhost serve` keeps Herdr's windows for yebisu on the iPad while the iPad
comes and goes, and answers for the gallery. The iPad runs `yebisu-modhost attach`
over SSH; that relays its standard input and output to the resident program and
starts it when none runs. The contract is docs/remote-scene.md in yebisu.

```text
iPad -- ssh -- yebisu-modhost attach -- serve.sock -- yebisu-modhost serve -- window.sock -- yebisu-window
                                                       | gallery                              | mods
```

| Command | What it does |
| -- | -- |
| `attach [--proto 2]` | relays a client. `attach --proto 1 …` is the older runner of single mods |
| `serve` | is the resident program; one for each user, a second one ends at once |
| `status`, `stop` | asks the running one, or ends it. `stop` returns when it has ended |
| `install-service [--write] [--enable]` | prints the systemd user unit or launchd agent. `--write` puts it where the system looks for it; only `--enable` starts it, now and at every login |
| `refresh [--most <count>] [--sandbox <program>] [<key> …]` | asks for a newer index and tries entries that are new, see below |

`yebisu-serve` is the same program without the older runner, which links GPUI.

## Install on a host

1. Build: `cargo build --release -p yebisu-modhost` and `host/build.py`
   ([host/README.md](../../host/README.md)).
2. Put `yebisu-modhost` into `~/.local/bin`, `~/.cargo/bin`, `/opt/homebrew/bin` or
   `/usr/local/bin`; yebisu looks there.
3. Put `window`, `yebisu-shim`, `shims` and `defaults` from `host/target` into
   `lib/yebisu-modhost` beside that folder, `~/.local/lib/yebisu-modhost` for example.
   Run from a checkout, the program finds `host/target` by itself. `YEBISU_PARTS`
   names any other folder.

That is all: the first connection starts it. A service is only needed if Herdr's
windows shall run before the first connection after a login.

## Files

| Where | What |
| -- | -- |
| `~/.local/state/yebisu-modhost` (mode 0700) | the sockets, `window/herdr-app` where the parts have only `yebisu-window`, `serve.log`, `window.log`, the index, `commits/` with the files of entries by commit, `gallery.json` with what is approved and installed, `tries.json` |
| `~/.config/herdr-app-ipad` | Herdr's app home for the iPad, apart from the desktop app's `herdr-app`. Its first `settings.json` turns updates and telemetry off, and its `shared.json` skips the welcome |

It lies below the home folder because mods may only read files there. The spaces and
terminals are those of the person's own core, shared with the desktop app.
`YEBISU_MODHOST_HOME` and `YEBISU_APP_HOME` move the two folders, for tests.

## The window

`serve` starts `yebisu-window` with the shims first on the person's own `PATH`. It runs
under Herdr's name, as `window/herdr-app` of its parts, because mods and their tools look
for that ([host/README.md](../../host/README.md), "Its name"); `status` gives the path. If
the parts have only `yebisu-window`, that gets the name in the folder of the state. The
folder is last on that `PATH`, so a mod that calls `herdr-app do …` gets
the person's own Herdr or, on a host without one, this program.

When it ends by itself it starts again, after 0.1, 0.3, 0.9 and 2.7 s; the fifth end
within two minutes leaves it down until a client comes or something is removed, and the
client is told. One that answers nothing for 75 s is ended. It is ended with Herdr's own
`app.quit`, which saves documents; TERM and KILL follow after 12 and 14 s.

With the window end the programs its mods started, also those in process groups of
their own: on Linux they are found by a mark in their environment, elsewhere as its
descendants, which are looked at every 15 s; so after a crash there the newest may stay.
Herdr's core, its terminals and everything started in a terminal stay, because they
belong to the person and are shown on the desktop too. So a terminal that a mod opened
stays as well.

## The gallery

The rules are those of docs/remote-scene.md, "The gallery". `yebisu-gallery` reads,
plans and installs; this crate decides when.

- **Nothing runs before its approval.** An approval is the hash of every file that would be
  installed, parts of other repositories included. It is computed anew before every
  installation. The app home never holds files of an entry
  that is not approved, is stopped or was removed: `serve` checks that before it starts
  the window, so a crash between two writes changes nothing.
- **Approved code has the full power of the person.** There is no sandbox. The statement
  the iPad shows says so.
- **Updating, stopping and removing end the window**, because Herdr cannot unload code.
  It is back after a second or two. A first installation leaves it running.
- **Stopping waits for nothing** but the window's end: what may have to fetch or read an
  entry has another thread (`gallery/mod.rs`) and never holds the lock on the app home.
- **With the whole gallery stopped** only Herdr's own mods run. Those of the person, and
  whatever mods wrote beside them, lie in `mods-stopped` of the app home until it is
  started again.
- **Programs of the host are never installed.** The answer has the command from the
  entry's documents and whether the program is missing.

## refresh

`refresh` asks for the index now and tries at most 25 entries that are new at their
commit, the youngest first. Nobody approved them, so their code runs only where it can
do no harm: in bubblewrap (Linux), without network, without the person's files, with an
app home that is thrown away, for at most 60 s for each mod. `--sandbox <program>` names
another isolation: it is called as `program <folder> <command> <arguments …>` and has to
keep the command from everything but the folder. Without either, entries are read and
not run. What comes of it is in `tries.json` and in the list on the iPad: "Loads",
"Fails" with the reason, or "Not run yet". It is Herdr's own `check`: the mod loads and
describes its view once. That says nothing about whether it works well.

## Tests

`cargo test -p yebisu-serve` runs the real commands against a stand-in for the window
(`tests/support/window.rs`) and a gallery made on the spot: `tests/attach.rs` the link and
crashes, `tests/gallery.rs` approval, updates, stopping, removing and work without a
network, `tests/untrusted.rs` entries that mean harm, `tests/ipad.rs` the same link with yebisu's own `yebisu-scene-client`.

`examples/drive.rs` does it with the real window, the real index and entries of the
gallery; it runs their code, so use it in a sandbox. On 2026-12-25, on Linux with
herdr-app 0.1.21 and herdr-core 0.1.23, it listed, read, approved, installed, opened,
tapped, stopped, started and removed `mods:dariuszparys/herdr-pomodoro/` and
`layouts:jinjiebewater/herdr-t3/`. Afterwards the app home had the same files as before,
except what Herdr itself writes there. The gallery with the real window was not run on
macOS yet.

CI runs the tests on Linux and macOS, and on both the installation above with the real
window and Herdr's core, on macOS also as a launchd agent
([host/smoke.py](../../host/smoke.py)).
