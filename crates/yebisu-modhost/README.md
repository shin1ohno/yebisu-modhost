# Linux headless runner prototype (SH1-162)

This crate loads unmodified Herdr JS mod bundles into gpui-shell 0.7.1 on
GPUI 0.3.8's native Linux headless platform. No X11/Wayland display or GPU
render target is required. Herdr, herdr-core and herdr-app are never modified,
launched, signalled, or contacted.

The prototype takes an **isolated, copied bundle home** and writes snapshots
to a separate output directory, or serves one copy over stdio with `attach`
(below). It has no daemon, service installation, approval store, or interactive
client. Installation
and updates remain the owner's responsibility; the accepted production plan is
`cargo install` through the setup cookbook, not GitHub Release binaries.

## Inputs and execution

`scripts/prepare-fixtures.py` accepts local clean clones of herdr-app,
rabeeh-ta/herdr-git-graph and vytasgavelis/herdr-reviewer at the commits pinned
in that script. It creates a new scratch home and records each copied file's
SHA-256 plus the source commit. It does not execute the projects' installers.
The Git Graph and reviewer entries were checked in https://herdr.dev/gallery/?type=mods.

```sh
python3 crates/yebisu-modhost/scripts/prepare-fixtures.py \
  /path/to/herdr-app /path/to/herdr-git-graph /path/to/herdr-reviewer /scratch/pinned-home
cargo build -p yebisu-modhost
./target/debug/yebisu-modhost /scratch/pinned-home /scratch/capture 10 \
  workspace-status,terminals-bar,tabs,git-graph,reviewer
python3 crates/yebisu-modhost/scripts/measure.py \
  ./target/debug/yebisu-modhost /scratch/pinned-home /scratch/measurements
```

The Herdr adapter supplies one explicitly synthetic space and tab (no live sessions,
focused repository or agents), a fixed palette, and ephemeral shared state.
`exec`, `hc`, filesystem operations, client commands/overlays/toasts return
explicit errors (attached, `exec("open", [https URL])` and the gateway calls
with a wire mapping reach the renderer instead); `nextCommand` waits without
polling. These captures demonstrate
VM initialization, layout and snapshot export, not git operations, reviews sent
to agents, or compatibility with every screen of these mods.

Measured Linux results and their workload limits are in [MEASUREMENTS.md](MEASUREMENTS.md).

## Frame ownership

A capacity-one wake channel coalesces GPUI invalidations and next-frame demand.
The runner waits for a wake, limits each copy to one cycle every 34 ms, runs
native draw/layout, clears its element arena, and executes the callbacks which
were pending before the cycle. Newly queued callbacks run on a later cycle.
When no dirty view/callback remains it waits for the next wake. Native timers
and asynchronous completions run on GPUI's executor and invalidate their own
views. After native layout the capture checks both the shell generation and
all previously published retained entity state, config, selection and subscriptions.
An Input-only host update produces a new publication/state revision without
requiring its parent to rebuild. Unchanged wakeups do not publish. The single
root view receives a fresh copy-wide generation on each publication; this offline
prototype does not retain callback leases for interactive dispatch.

The copied Input selection getter returns UTF-16 positions. The adapter converts
those positions against the same captured text to wire UTF-8 byte offsets,
rejecting invalid boundaries. Its wire action table is empty, matching the offline
host's empty command catalog; named ActionCallback operations are rejected until
an interactive adapter supplies a negotiated action catalog. The gateway calls (`run`,
`setAgentOrder`, `openOverlay`, `closeOverlay`, `notify`) go through
`yebisu-mod-runner`'s gateway client; this offline runner has no operating
connection, so each fails with A13's explicit `no_operating_connection`.
`inspect` performs Hello/HelloAck with the reflection-table digests the
capture recorded (a mismatch is refused) and adopts the publication through
`yebisu-mod-renderer` under the negotiated limits. The herdr-app argument
mappings and the shell's own clipboard and open-URL calls remain in the root
TODO.md.

## Attach over stdio

`yebisu-modhost attach --proto 1 <isolated-home> <state-directory> <mod>` serves
one copy of one mod to the renderer at the other end of stdin and stdout, in the
wire's frames: JSON control messages on channel 0 and publication bytes as
numbered chunks on data channels. This protocol's attach hosts the copy in its
own process. `attach` without a number, or `attach --proto 2`, is another thing:
it relays Herdr's whole windows from the resident program, see
[yebisu-serve](../yebisu-serve/README.md).
The state directory holds the mod's storage and SVG sidecars and is never sent.

- **Handshake.** The first frame must be a session-scoped Hello within 5 s. The
  runner answers with `answer_hello` and its own reflection-table digests; a
  mismatch or a missing required feature is refused before any mod code loads,
  and the process exits non-zero. Before HelloAck the renderer knows neither
  boot nor epoch, so its Hello envelope carries placeholders; the runner takes
  the host and client the Hello names and stamps every later envelope with them
  and its own boot and epoch. The HelloAck envelope's `owner_fence` is the
  copy's fence.
- **Publications.** Each changed frame is sent uncompressed (protocol 1
  negotiates no compression) as PublishBegin, numbered chunks on a new data
  channel, then PublishCommit after the last chunk. Control frames go first
  between any two chunks. Each data channel starts with 256 KiB of credit,
  counted per chunk frame payload as it is sent and returned by the renderer's
  CREDIT frames. A publication that has not started is replaced by a newer one.
- **Gateway.** `run` without arguments, `setAgentOrder` and `closeOverlay`
  become GatewayRequests; `openOverlay`, `notify` and `run` with arguments fail
  as `unsupported` until the root TODO.md mapping is decided. herdr-app's calls
  return at once, and the GatewayReply settles the pending request (reported on
  stderr as `attach: gateway <id> settled: …`).
- **Device permissions.** A key Action must target the node that tracks the
  focused element in one of the last eight publications; the runner dispatches
  the key to the window, and inside the mod's handler `exec("open", [https
  URL])` retains that Action's OpenUrl permission and sends a DeviceRequest. The
  URL is never opened on the host. The DeviceReply settles the mod's promise
  (`ok` resolves; `expired`, `denied` and a closed connection reject). The
  Action ends when the handler returns, and unretained permissions go with it.
  Other Action kinds are refused in this stage.
- **End.** End of input or a CLOSE frame cancels pending requests and exits 0;
  a broken frame exits non-zero.

`tests/attach.rs` runs the binary against the renderer core in the test process:
Hello to an adopted publication, a `run` the renderer's Policy refuses
(`policy_denied`) beside one it allows, a key whose permission is spent within
the second (opened) and one spent 1.5 s later (`expired`, seen by the mod), and
a Hello with other table digests refused before the mod loads.

The native headless integration test exercises a real JS timer, `cx.notify`,
draw and the wire-decoded text from initial state 0 through state 3. It also
checks a layout callback and rejects a valid frame under a mismatched receiving
session. Native Input fixtures also verify Japanese/emoji and mixed-accent cursor
positions, Input-only value/config/selection updates and subscription-only
changes received without a parent rebuild, and an empty VirtualList received
with a list manifest keyed by its view generation.
A missing mod must fail before starting the application.
A mod that fails after start is printed to stderr at once and makes the runner
exit non-zero when its duration ends, on macOS too: there `quit()` ends the
process inside the run loop, so the exit status is decided before quitting.

The Input and VirtualList tests read publications as they arrive and end on the
publication they wait for; the runner's duration is only an upper bound. Their
fixtures start changing state after the first frame was laid out, and no
assertion depends on which changes share a frame: the runner merges every change
made before its next frame into one publication, so wall-clock spacing between
changes cannot decide how many publications a loaded host produces.

Each publication writes `.frames` (zstd-compressed wire JSON as numbered
`[index u32 LE][bytes]` data chunks on channel 1, the wire's raw chunk shape,
renamed into place after its sidecars, so a reader that sees it sees the whole
publication), `.begin.json` (the `PublishBegin` header: total bytes, chunk
count, SHA-256 and channel), `.identity.json` (offline expected receiving
context), `.publish.json` and `.tree` diagnostics, plus SVG assets by digest.
Verify a capture with `yebisu-modhost inspect /scratch/capture/reviewer-0001.frames`;
this independently reassembles the chunks through the wire's `PublishAssembler`
(count, total and digest), decompresses and validates the envelope and asset
bytes.

Every VirtualList node carries a VirtualScroll entity (design A2, audit X6). A
list given `track_scroll(handle)` is bound to that handle's entity. A list
without one keeps its position under its own name in the shell, so the runner
publishes that position as a wire-only VirtualScroll entity whose id is derived
from the list name (at or above 2^63, beside the root View's `u64::MAX`; script
handles stay below 2^53). The local
identity sidecar is not authenticated and is not an SSH session or client lease.
The measurement script runs this receiving check on every emitted publication.

## Scope and remaining contracts

This is a Linux prototype, not the full G1 gate or a deployable resident service.
The adapter currently rejects unsupported components and nonempty virtual-list
row captures instead of inventing their state. Offline output cannot be used
as an interactive lease. Attached, only key Actions on the focused element are
dispatched; click and other Actions, input editing, row/asset delivery over the
wire, leases, authority, pause/unload and background grants are not
implemented.

Design review F1: a future update recovery which finds a new disk binary must
skip **build/rename only**, then request shutdown and correlate this operation's
StopRequested/StopAck before restart. This prototype has no updater or shutdown
IPC, and does not claim that gate passed.

Design review F2: `/proc/sys/kernel/random/boot_id` on pro-dev is a separate
`none[/.lxc-boot-id]` tmpfs mount; the observed time-namespace offsets are zero.
Neither fact proves that the ID and CLOCK_BOOTTIME share a lifetime across CT,
parent-host or namespace restarts. No background-grant restoration is implemented.
A future implementation must validate those cases or stop safely until time
can be verified; it must never assume the pair comes from the parent host.

Review F3: the production G4 matrix has six sequences. No G4 check is claimed here.
