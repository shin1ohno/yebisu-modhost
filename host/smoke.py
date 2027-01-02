#!/usr/bin/env python3
"""Runs what build.py built, without a display, and looks at it as the iPad would.

  smoke.py [--service]

1. `yebisu-window` by itself, on a home without Herdr's core: it has to answer on
   its socket and to end when told.
2. The installation of crates/yebisu-serve/README.md: `attach` starts the resident
   program, a client sees Herdr, the shims reach that client or run the real
   program, and `stop` ends the window but neither the core nor its terminals.
3. With --service, macOS only: the same program as a launchd agent.

It installs into HOME and ends the core it finds there, so give it a home that is
thrown away, or a machine: CI does. It needs `build.py test --no-run`, which makes
the client (remote-window/examples/probe.rs), and `cargo build --release -p
yebisu-serve`. Without a `herdr-core` on PATH it runs Herdr's own installer.
"""
import json
import os
import plistlib
import shutil
import signal
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HOST = Path(__file__).resolve().parent
TARGET = HOST / "target"
PROBE = Path(os.environ.get("YEBISU_PROBE") or TARGET / "cargo/release/examples/probe")
SERVE = Path(os.environ.get("YEBISU_SERVE") or HOST.parent / "target/release/yebisu-serve")
HOME = Path.home()
PROGRAM = HOME / ".local/bin/yebisu-modhost"
PARTS = HOME / ".local/lib/yebisu-modhost"
STATE = HOME / ".local/state/yebisu-modhost"
APP = HOME / ".config/yebisu/herdr-app"
CORE_VERSION = "0.1.23"
CORE_INSTALLER = "https://releases.herdr.dev/core/install.sh"
IS_MAC = sys.platform == "darwin"
# The first start of a program that macOS has not seen takes a while.
PATIENCE = 60
QUIET = {"HERDR_APP_NO_UPDATE": "1", "HERDR_TELEMETRY": "0", "DO_NOT_TRACK": "1"}


class Failed(Exception):
    pass


def environment(**more):
    kept = ("HOME", "LANG", "PATH", "SHELL", "TMPDIR", "USER", "LOGNAME")
    return {**{name: os.environ[name] for name in kept if name in os.environ}, **QUIET, **more}


def run(*command, env=None, given=None, fails=False):
    """What it prints. A command that does not end is a failure too."""
    done = subprocess.run([str(word) for word in command], env=env or environment(), input=given,
                          capture_output=True, text=True, timeout=2 * PATIENCE)
    if (done.returncode != 0) != fails:
        raise Failed(f"{command}: status {done.returncode}\n{done.stdout}{done.stderr}")
    return done.stdout


def wait_for(what, is_there):
    end = time.monotonic() + PATIENCE
    while not (found := is_there()):
        if time.monotonic() > end:
            raise Failed(f"not in time: {what}")
        time.sleep(0.05)
    return found


def is_running(process):
    shown = subprocess.run(["ps", "-o", "stat=", "-p", str(process)], capture_output=True, text=True)
    return shown.stdout.strip()[:1] not in ("", "Z")


def probe(socket, *lines):
    print("$ probe", *lines, sep="\n    ", flush=True)
    said = run(PROBE, socket, given="".join(f"{line}\n" for line in lines))
    print(said, flush=True)
    return said


def window_alone():
    with tempfile.TemporaryDirectory(prefix="yebisu", dir="/tmp") as folder:
        root = Path(folder)
        socket = root / "window.sock"
        (root / "nothing").mkdir()
        env = environment(HOME=folder, HERDR_APP_HOME=str(root / "app"), HERDR_CORE_DIRS=str(root / "nothing"),
                          YEBISU_REMOTE=str(socket))
        with open(root / "log", "w+") as log:
            window = subprocess.Popen([TARGET / "yebisu-window"], env=env, stdin=subprocess.DEVNULL,
                                      stdout=log, stderr=log)
            try:
                wait_for("the socket", lambda: socket.exists() or window.poll() is not None)
                probe(socket, "wait Herdr needs herdr-core", "screen", "counts")
                window.send_signal(signal.SIGTERM)
                window.wait(PATIENCE)
            except (Failed, subprocess.TimeoutExpired):
                window.kill()
                log.seek(0)
                print(log.read())
                raise


def install():
    """As crates/yebisu-serve/README.md says."""
    for folder in (PROGRAM.parent, PARTS):
        folder.mkdir(parents=True, exist_ok=True)
    shutil.copy(SERVE, PROGRAM)
    shutil.copy(TARGET / "yebisu-shim", PARTS / "yebisu-shim")
    for name in ("window", "shims", "defaults"):
        shutil.copytree(TARGET / name, PARTS / name, symlinks=True, dirs_exist_ok=True)
    os.environ["PATH"] = f"{PROGRAM.parent}:{os.environ['PATH']}"
    if not shutil.which("herdr-core"):
        script = run("curl", "-fsSL", CORE_INSTALLER)
        print(run("sh", env=environment(HC_VERSION=CORE_VERSION), given=script))


def status():
    return json.loads(run(PROGRAM, "status"))


def window_id(serve):
    shown = run("ps", "-A", "-ww", "-o", "pid=,ppid=,comm=").splitlines()
    parents = {int(process): int(parent) for process, parent, _ in (line.split(None, 2) for line in shown)}
    for line in shown:
        process, _, name = line.split(None, 2)
        # Under Herdr's own name, which mods look for.
        if Path(name.strip()).name != "herdr-app":
            continue
        # On Linux a keeper of orphans stands between the two.
        above = parents[int(process)]
        if serve in (above, parents.get(above)):
            return int(process)
    raise Failed("the resident program has no window\n" + "\n".join(shown))


def shims_reach_the_client(socket):
    """Programs that a mod starts, while a client is there and then without one."""
    copied = HOME / "copied"
    if not IS_MAC:
        # The real one, which only macOS has.
        real = HOME / "real/pbcopy"
        real.parent.mkdir(exist_ok=True)
        real.write_text(f"#!/bin/sh\ncat > '{copied}'\n")
        real.chmod(0o755)
    path = f"{PARTS / 'shims'}:{HOME / 'real'}:{os.environ['PATH']}"
    env = environment(PATH=path, YEBISU_REMOTE=str(socket))
    client = subprocess.Popen([PROBE, socket], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
    client.stdin.write("wait Spaces\nscreen\n")
    client.stdin.flush()
    client.stdout.readline()
    run("open", "https://example.com/", env=env)
    run("open", "-R", HOME, env=env)
    run("pbcopy", env=env, given="copied")
    run("osascript", "-e", 'display notification "body" with title "title"', env=env)
    heard, _ = client.communicate("sleep 500\nheard\n", timeout=PATIENCE)
    if client.returncode:
        raise Failed("the client failed")
    for wanted in ('OpenUrl { url: "https://example.com/" }', f'OpenFile {{ path: "{HOME}", reveal: true }}',
                   'ClipboardWrite { text: "copied" }', 'title: "title", body: "body"'):
        if wanted not in heard:
            raise Failed(f"the client did not hear {wanted}:\n{heard}")

    def runs_the_real_one():
        run("pbcopy", env=env, given="alone")
        return run("/usr/bin/pbpaste") == "alone" if IS_MAC else copied.exists() and copied.read_text() == "alone"

    wait_for("the real pbcopy", runs_the_real_one)
    print("in a login shell `open` is", run("/bin/sh", "-lc", "command -v open", env=env), end="")
    print("the shims reach the client, and without one the real program")


def look_and_stop(serve_socket):
    """A terminal has to outlive the window and to be there again after it."""
    serve = status()["process"]
    window = window_id(serve)
    run(PARTS / "window/herdr-app", "do", "space.new", "--name", "smoke", "--folder", HOME, "--argv", '["sleep", "4711"]',
        env=environment(HERDR_APP_HOME=str(APP)))
    probe(serve_socket, "wait smoke", "screen")
    ours = [line.split(None, 1) for line in run("ps", "-A", "-ww", "-o", "pid=,args=").splitlines()]
    terminal = [int(words[0]) for words in ours if words[1:] and words[1].strip() == "sleep 4711"]
    if len(terminal) != 1:
        raise Failed(f"the terminal does not run: {terminal}")
    # Herdr writes this when its window closes, with everything else it saves then.
    saved = APP / "window.json"
    saved.unlink(missing_ok=True)
    start = time.monotonic()
    run(PROGRAM, "stop")
    print(f"stopped after {time.monotonic() - start:.1f} s")
    if is_running(serve) or is_running(window):
        raise Failed("something still runs after stop")
    if not saved.exists():
        raise Failed("Herdr did not save at its end")
    if not is_running(terminal[0]):
        raise Failed("the terminal ended with the window")
    print("the terminal outlived the window")


def start_and_look():
    run(PROGRAM, "attach", "--proto", "2", given="")
    print(status())
    probe(STATE / "serve.sock", "wait Spaces", "screen", "counts")


def resident():
    start_and_look()
    shims_reach_the_client(STATE / "window.sock")
    look_and_stop(STATE / "serve.sock")
    # The terminal is still known.
    start_and_look()
    probe(STATE / "serve.sock", "wait smoke")
    run(PROGRAM, "stop")


def service():
    print(run(PROGRAM, "install-service", "--write", "--enable"))
    agent = HOME / "Library/LaunchAgents/com.shin1ohno.yebisu-modhost.plist"
    label = plistlib.loads(agent.read_bytes())["Label"]
    target = f"gui/{os.getuid()}/{label}"
    try:
        wait_for("the agent's socket", (STATE / "serve.sock").exists)
        shown = run("launchctl", "print", target)
        if f"pid = {status()['process']}\n" not in shown:
            raise Failed(f"launchd does not run it:\n{shown}")
        probe(STATE / "serve.sock", "wait Spaces")
        run(PROGRAM, "stop")
        # It ended well, so launchd leaves it; the next client has it started.
        time.sleep(12)
        run(PROGRAM, "status", fails=True)
        run(PROGRAM, "attach", "--proto", "2", given="")
        shown = run("launchctl", "print", target)
        if f"pid = {status()['process']}\n" not in shown:
            raise Failed(f"attach did not ask launchd:\n{shown}")
        run(PROGRAM, "stop")
        print("launchd runs it")
    finally:
        subprocess.run(["launchctl", "bootout", target])
        agent.unlink()


def show_logs():
    crashes = (HOME / "Library/Logs/DiagnosticReports").glob("yebisu-*")
    for path in (STATE / "serve.log", STATE / "window.log", *crashes):
        if path.exists():
            print(f"--- {path}\n{path.read_text(errors='replace')[-8000:]}", flush=True)


def main(arguments):
    if arguments not in ([], ["--service"]):
        sys.exit(__doc__)
    parts = [window_alone, install, resident, *([service] if arguments else [])]
    failed = []
    try:
        for part in parts:
            print(f"--- {part.__name__}", flush=True)
            try:
                part()
            except (Failed, OSError, subprocess.TimeoutExpired) as error:
                failed.append(part.__name__)
                print(f"smoke.py: {error}", flush=True)
                show_logs()
                # Whatever it left must not disturb the next one.
                if PROGRAM.exists():
                    subprocess.run([PROGRAM, "stop"], env=environment(), capture_output=True)
    finally:
        if shutil.which("herdr-core"):
            subprocess.run(["herdr-core", "server", "stop"], stdout=subprocess.DEVNULL)
    if failed:
        sys.exit(f"smoke.py: failed: {', '.join(failed)}")


if __name__ == "__main__":
    main(sys.argv[1:])
