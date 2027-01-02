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
| `~/.local/state/yebisu-modhost` (mode 0700) | the sockets, `window/herdr-app` where the parts have only `yebisu-window`, `serve.log`, `window.log`, the index, `commits/` with the files of entries by commit, `gallery.json` with what is approved and installed, `tries.json`, `setups/` with a folder for each entry that has steps, `programs/` with links to the programs they made, `for-ipad` and `ipad/herdr-app`, see "Herdr's folder" |
| `~/.config/yebisu/herdr-app` | Herdr's app home for the iPad, apart from the desktop app's `~/.config/herdr-app`, on every host. Its first `settings.json` turns updates and telemetry off, and its `shared.json` skips the welcome |

It lies below the home folder because mods may only read files there. The spaces and
terminals are those of the person's own core, shared with the desktop app.
`YEBISU_MODHOST_HOME` and `YEBISU_APP_HOME` move the two folders, for tests.

## Herdr's folder

The iPad has a folder of its own also where there is no desktop app, so that everything is
the same everywhere. Its last name is the usual one, because code tells a core by it. Most
mods ask Herdr for its folder and find this one. For the others the host sees to it:

- **Texts.** In what an entry installs and in what its steps put into the person's folders,
  every path to `~/.config/herdr-app` leads to the iPad's folder, in whatever way it is put
  together (`yebisu_gallery::setup::settings::app_home`). Three things stay: what is said about
  another computer (`on: machine`, `--on`, `ssh`), because the folder there is the usual one; the
  usual place beside the iPad's in a list of places, as a guard has it or who looks for a
  file; and documents for people (README, RECIPE, CHANGELOG, licences, `docs/`). What the
  person had in a file before keeps its paths, and so does a command of theirs that a new one
  starts.
- **What a terminal or an agent starts.** There `HERDR_APP_HOME` is the desktop's or is not
  set, and without the desktop app no shell finds `herdr-app`. So `for-ipad` stands in
  front of each command in an agent's settings that is about something of the entry, and a
  program in `~/.local/bin` that has to do with Herdr is a small script that starts the
  entry's through it. `for-ipad` sets `HERDR_APP_HOME` and puts the window's program last on
  the `PATH`; `serve` writes it anew at every start. In texts of the home folder, a skill for
  example, and in the scripts and Node programs of a mod, `ipad/herdr-app` takes the place of
  `herdr-app` where that is started. The card has the lines as they are written, and for the
  files of the mods how many are other ones here. It works while `serve` does not run: `herdr-app` then says
  that there is no window.
- **The home folder of the steps** has the iPad's folder at the same path, and the usual path
  leads there.

Three things are not caught. Code that goes by `XDG_CONFIG_HOME` looks below that, also where
it is another folder than `~/.config`. A program that was built with the usual path in it
finds the iPad's folder only if it looks at `HERDR_APP_HOME` too. And code that goes two
folders up from Herdr's to find the home folder ends in `~/.config`.

## The window

`serve` starts `yebisu-window` with the shims first on the person's own `PATH`. It runs
under Herdr's name, as `window/herdr-app` of its parts, because mods and their tools look
for that ([host/README.md](../../host/README.md), "Its name"); `status` gives the path. If
the parts have only `yebisu-window`, that gets the name in the folder of the state. The
folder is last on that `PATH`, so a mod that calls `herdr-app do …` gets
the person's own Herdr or, on a host without one, this program. Before it comes `programs`
of the state folder, so what the setup of an entry made is found unless the person has
a program of that name.

When it ends by itself it starts again, after 0.1, 0.3, 0.9 and 2.7 s; the fifth end
within two minutes leaves it down until a client comes or something is removed, and the
client is told. One that answers nothing for 75 s is ended. It is ended with Herdr's own
`app.quit`, which saves documents; TERM and KILL follow after 12 and 14 s.

With the window end the programs its mods started. On Linux a small program between the
two (`keep-window`, `src/keeper.rs`) is where everything that detaches itself lands, so
all of it is found, whatever it does to its group, its session and its environment.
It is asked to end, held still and then forced, so nothing starts itself anew.
Elsewhere they are found as descendants, which are looked at every 15 s, and by a mark in
their environment; one that got rid of both stays. A program that a mod lets cron, systemd
or launchd start stays on every system.
Herdr's core, its terminals and everything started in a terminal stay, because they
belong to the person and are shown on the desktop too. So a terminal that a mod opened
stays as well. Where the core is below the window, without a user manager of systemd, a
program that left its terminal is known by the name of that in its environment; one that
forbids reading it stays, unless it was seen below the window.

## The gallery

The rules are those of docs/remote-scene.md, "The gallery". `yebisu-gallery` reads,
plans and installs; this crate decides when.

- **Nothing runs before its approval.** An approval is the hash of every file that would be
  installed, parts of other repositories included, and of the commits of these repositories
  where a step runs or copies something. It is computed anew before every installation. The app home never holds files of an entry
  that is not approved, is stopped or was removed: `serve` checks that before it starts
  the window, so a crash between two writes changes nothing.
- **An update is all or nothing** (`gallery/bring.rs`). What can be checked, such as a name
  that is taken, is checked before the card is made. The steps of the new version run in a
  folder of their own, and the state names the old one until everything of the new one is
  in. So a failure, a `stop` or the end of `serve` leaves the old one, or brings it back at
  the next start from its commit; if that cannot be, the state says why and the page and
  the card of the entry tell it.
- **Approved code has the full power of the person.** There is no sandbox. The statement
  the iPad shows says so.
- **Updating, stopping and removing end the window**, because Herdr cannot unload code.
  It is back after a second or two. A first installation leaves it running.
- **Stopping waits for nothing** but the window's end: what may have to fetch, read or run
  something has other threads (`gallery/mod.rs`). An installation is made ready beside the
  app home, which is locked only while names change.
- **With the whole gallery stopped** only Herdr's own mods run, written anew by it. Those of
  the person, whatever mods wrote beside them and the folders of Herdr's own mods lie in
  `mods-stopped` of the app home until it is started again; a file of a shipped mod that
  was changed comes back beside it with `-edited` in its name.
- **Missing programs of the host are never installed.** The answer has the exact command:
  that of the host's package manager where it has the program, else that of the entry's
  documents.

## Setup steps

Some entries need more than their files. `yebisu-gallery` finds the steps, the answer to
`details` shows each with its whole command or difference, the approval covers them, and
`gallery/setup.rs` does them once. `gallery/card.rs` says what they would do and how they
stand.

- Each entry has a folder in `setups` with `journal.json`, which lists what it has in the
  person's folders, `backup` with copies for that list, and `kept`. Each version has a folder
  in it by its hash: `work` with a copy of its repository, `home`, which is the `HOME` of its
  commands, `files`, `log.txt` and `done.json`. Only the one that is installed stays.
- `kept` (`gallery/kept.rs`) has what the person had before the entry came and what could not
  be put back, because somebody changed or deleted it since. A note names each of these files,
  so nothing here deletes them again, also when the entry is removed. The same counts for
  `both-status-lines.sh` where the person built it into a line of their own.
- A command runs as the person, without a terminal and with a time limit. On Linux
  `keep-step` lets no program below it get more rights, and ends all of them with it. On
  macOS `sudo` and the like are only stand-ins that refuse. `stop` and `remove` end it, and
  call off an entry that is not installed yet (`gallery/coming.rs`).
- A step that failed is told and the entry comes in without it. `install` tries the failed
  ones again, never those that worked.
- What the commands made for the user stays in `home`, and `gallery/made.rs` looks for it.
  Mods get what belongs into their folders, `programs` gets links to programs, and what was
  left in the home folder is linked or written there. `~/.local/bin` gets the programs that
  the mods look for there, that a mod which starts terminals, Herdr's list of programs or
  something in the home folder names, or that talk to Herdr.
  What programs write to, in `~/.config`, `~/.local/share` and `~/.local/state`, comes as files
  and not as links as long as it is not much, so that nothing written there is lost with a
  version.
- What they wrote into Herdr's folder beside the mods (`gallery/in_app.rs`) is taken over in the
  same way: data, tools, backgrounds, lists of programs. Its folders are real ones, and files up
  to 1 MB are files, because Herdr and the mods write there. Commands find copies of the JSON
  files there, of the layouts and of the themes, and a change to one that the person has is
  asked for as a difference; of the keys only what the entry's own list has not. Not taken over,
  and named in a note, are other mods, changed layouts, layouts that show a mod which is not
  there, and what is called like a backup or a temporary file (`.bak`, `tmp`, `backups` …).
  Copies of what the commands got are nothing new.
- All texts among that say where things lie here, and not where the commands had them
  (`gallery/results.rs`). Only a path to what is nowhere but in the folder of the version
  stays: the copy of the repository that an entry runs from, or a library of a program.
- Files beside the mods that the code looks for in Herdr's folder, such as `bin/` or a helper,
  are a step of their own (`gallery/needed.rs`).
- A status line that documents leave open ("-- <your command>") gets the person's there, in a
  script, and nothing if they have none.
- A file of the person that would change is shown as a difference, and is changed only
  after an approval of that difference. It is kept in `backup`, and comes back with `stop`
  and `remove` as it was; what somebody else changed in it meanwhile is kept and told.
  Each entry is a layer on the file (`gallery/layers.rs`), so that one can go alone.
- An update takes the old version back first. So its card, and what its commands get of the
  person's files, are worked out from these files without the old version
  (`gallery/without.rs`). What is another one than the old version has there is shown as such
  (`gallery/before.rs`), whatever brought the old one: a file, a folder, a script or a setting.
- A step is done if `placed.json` says so for this content and it lies there now. If the
  content is approved and a change of it to a file of the person is not, it asks. What the
  entry has in place counts as allowed and is written down as that before it is taken back,
  because other entries change what lies below it.
- The card has the names that the mods get here, so a hook stands there as it is written. An
  entry keeps its names over updates and while it is stopped.

It is no isolation. A command has the person's full rights and can write anywhere by an
absolute path; `HOME` only leads well-behaved ones aside.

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
network, `tests/setup.rs` setup steps, `tests/untrusted.rs` entries that mean harm,
`tests/update.rs` the card of an update, `tests/whole.rs` updates that fail or are cut,
`tests/again.rs` the state of each step, `tests/kept.rs` what is kept for the person,
`tests/folder.rs` the iPad's folder and what comes into it,
`tests/ipad.rs` the same link with yebisu's own `yebisu-scene-client`.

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
