# Follow-up work

- [ ] Settle the attach stage's contract gaps and finish its transport.
  - Description: `yebisu-modhost attach --proto 1` serves one copy over stdio
    (crates/yebisu-modhost/README.md "Attach over stdio"), but some of what it
    does is this stage's reading, not a decided contract: the Hello envelope's
    session before HelloAck (the renderer's host and client, the nonce as boot
    and epoch), the HelloAck envelope's `owner_fence` as the copy's fence, a key
    Action's `target` as the root view's node that tracks the focused element,
    and `exec("open", …)` reaching the device without the full-host grant. Click
    and other Actions are refused, assets and rows are not sent over the wire,
    data frames from the renderer are dropped instead of closing the
    connection, the A9 message rate is not counted, and attach hosts the copy
    itself. The resident `serve` exists now, but for protocol 2 only
    (crates/yebisu-serve): it keeps Herdr's whole windows, not single copies.
  - Reason: the first four are wire-contract readings for the design owner;
    the rest need the resident serve (unit 5) or the interactive adapter.
  - First step: put the four readings to the owner against the design
    document's appendix A1 (Hello, envelope), A4 (Action) and A12 (URL
    permissions), and record the decision.
  - Close condition: each reading is decided in the design document, and
    attach relays to `serve` with click dispatch and asset delivery covered by
    `tests/attach.rs`.
- [ ] Map herdr-app's host API arguments onto the wire gateway operations.
  - Description: herdr-app's `run(name, args)` takes a JSON object of named
    arguments while `GatewayOperation::Run.args` is a string list;
    `openOverlay(spec)` names a mod or layout and `notify(n)` a notification,
    while the wire carries an `Overlay`; both herdr-app calls return an overlay
    ID synchronously, while the gateway answers asynchronously
    (herdr-app src/mods.rs:1263-1346). `gateway.rs` therefore maps only
    `setAgentOrder`, `closeOverlay` and `run` without arguments.
  - Reason: changing the wire shapes is a contract decision for the design
    owner, not an adapter detail.
  - First step: propose the `Run.args` and overlay-spec representations in a
    design note and get the owner's decision.
  - Close condition: every gateway call of the five bundled/top mods has a wire
    mapping with a receiving-side test.
- [ ] Route the shell's clipboard and open-URL calls through device permissions.
  - Description: gpui-shell's `__clipboard_write_text` and `__open_url` call
    GPUI directly (vendor/gpui-kit/crates/shell/src/engine/quickjs/host.rs:92-94);
    on the runner they must instead retain the current Action's permission via
    `DeviceClient` and send a `DeviceRequest` (open-URL values as
    `normalize_url` output).
  - Reason: the vendored shell has no hook for a host-side device gateway.
  - First step: add a host callback to the vendored shell for these two calls,
    gated by the existing capability check.
  - Close condition: a headless fixture's tap handler opens a URL through a
    retained permission and the renderer core accepts it once.
