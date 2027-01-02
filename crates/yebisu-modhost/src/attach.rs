//! `yebisu-modhost attach --proto 1 <isolated-home> <state-directory> <mod>`:
//! serve one copy of one mod to the renderer at the other end of stdin and
//! stdout, framed as the wire crate describes (`[channel][kind][len]`, JSON
//! control on channel 0, publication bytes on data channels).
//!
//! Stage: this protocol's attach hosts the copy in its own process. Protocol 2
//! is another one, for Herdr's whole windows; it relays stdio to the resident
//! `serve` of the crate yebisu-serve and never comes here.
//!
//! The order is the wire's: Hello in, HelloAck out, and only then the mod
//! loads, so its `init` already reaches the renderer. Each changed frame goes
//! out as a publication. A reply settles the gateway or device request it
//! names; a key Action goes to the focused element while the Action's
//! permissions can be retained.
use crate::{
    capture,
    connection::{Connection, Routed},
    gateway::wire_name,
    host,
    transport::{self, Inbound, Outbound},
};
use anyhow::{Context as _, Result, bail};
use gpui::{
    AnyWindowHandle, App, AppContext, AsyncApp, Entity, WindowBounds, WindowOptions, bounds, point,
    px, size,
};
use gpui_shell::{Capabilities, ScriptView, ShellRoot, ShellRuntime, policy::Policy};
use std::{
    cell::RefCell,
    path::PathBuf,
    rc::Rc,
    time::{Duration, Instant},
};
use yebisu_mod_runner as runner;
use yebisu_mod_wire as wire;
use yebisu_mod_wire::Counter;

pub const USAGE: &str = "attach --proto 1 <isolated-home> <state-directory> <mod>";
/// Appendix A9: the Hello must arrive within 5 seconds.
const HELLO_DEADLINE: Duration = Duration::from_secs(5);

/// The copy this process serves.
struct Served {
    home: PathBuf,
    /// Storage and asset sidecars; never sent.
    scratch: PathBuf,
    name: String,
    incarnation: String,
}

pub fn run(args: &[String]) -> Result<()> {
    let [flag, proto, home, scratch, name] = args else {
        bail!("usage: yebisu-modhost {USAGE}");
    };
    anyhow::ensure!(
        flag == "--proto" && proto == "1",
        "attach speaks protocol 1 only; usage: yebisu-modhost {USAGE}"
    );
    let home = PathBuf::from(home).canonicalize()?;
    let scratch = PathBuf::from(scratch);
    std::fs::create_dir_all(&scratch)?;
    crate::check_mod(&home, name)?;
    let served = Served {
        home,
        scratch,
        name: name.clone(),
        incarnation: crate::random_id()?,
    };
    let copy = wire::CopyInfo {
        id: served.name.clone(),
        incarnation: wire::Id128::new(served.incarnation.clone())?,
        r#mod: wire::ModIdentity {
            location: wire::ModLocation::HerdrApp,
            name: served.name.clone(),
        },
    };
    let (inbound, out) = transport::start();
    let link = handshake(&inbound, &out, &copy)?;
    let connection = Rc::new(RefCell::new(Connection::live(link, out)));
    gpui::Application::with_platform(gpui_platform::current_platform(true))
        .with_assets(gpui_shell::AppAssets::new(served.home.clone()))
        .run(move |cx| {
            gpui_shell::init(cx);
            let runtime = ShellRuntime::new(cx).expect("initialize shell runtime");
            let mounted = mount(cx, &runtime, &served, connection.clone())
                .unwrap_or_else(|error| fail(&format!("{}: {error:#}", served.name)));
            route(cx, inbound, connection.clone(), mounted.handle);
            frames(cx, runtime, mounted, served, connection);
        });
    Ok(())
}

/// Hello in, HelloAck out, before any mod code runs.
fn handshake(
    inbound: &async_channel::Receiver<Inbound>,
    out: &Outbound,
    copy: &wire::CopyInfo,
) -> Result<runner::CopyLink> {
    let deadline = hello_deadline();
    let frame = match inbound.recv_blocking() {
        Ok(Inbound::Frame(frame)) => frame,
        Ok(Inbound::Closed(reason)) => bail!(
            "the renderer closed before Hello: {}",
            reason.as_deref().unwrap_or("end of input")
        ),
        Err(_) => bail!("the transport ended before Hello"),
    };
    drop(deadline);
    let offered = wire::NegotiatedLimits::default();
    let hello: wire::Envelope<wire::Hello> =
        runner::decode_control(&frame, &offered).context("Hello")?;
    // Before HelloAck the renderer knows neither boot nor epoch. It names the
    // host it verified over SSH and itself, in the session scope; the runner
    // stamps every later envelope with that host and client.
    anyhow::ensure!(
        matches!(hello.scope, wire::Scope::Session {}) && hello.session.client == hello.body.client,
        "Hello must be session-scoped and name its own client"
    );
    let serve = runner::ServeIdentity {
        serve: wire::ServeVersion {
            version: env!("CARGO_PKG_VERSION").into(),
            commit: "unrecorded".into(),
        },
        boot: wire::Id128::new(crate::random_id()?)?,
        epoch: wire::Id128::new(crate::random_id()?)?,
        digests: yebisu_modhost::tables().digests()?,
        required: vec![],
        limits: offered,
        copies: vec![copy.clone()],
    };
    // A digest or feature mismatch is refused here, before any mod code loads.
    let ack = runner::answer_hello(&hello.body, &serve).context("Hello refused")?;
    let session = wire::Session {
        host: hello.session.host.clone(),
        boot: ack.boot.clone(),
        client: hello.body.client.clone(),
        epoch: ack.epoch.clone(),
    };
    // The first operating connection's fence. A later connection to the same
    // copy raises it (A1); that is serve's job, which this stage has no second
    // connection for.
    let owner_fence = Counter(1);
    let reply = wire::Envelope::new(
        session.clone(),
        wire::Scope::Session {},
        owner_fence,
        "runner-hello".into(),
        Counter(1),
        ack.clone(),
    );
    out.control(runner::encode_control(&reply, &ack.limits)?);
    let context = wire::ReceiveContext {
        session,
        scope: wire::Scope::Copy {
            id: copy.id.clone(),
            incarnation: copy.incarnation.clone(),
        },
        owner_fence,
    };
    Ok(runner::CopyLink::new(context, ack.limits)?)
}

/// End the process if no Hello arrives in time; drop the sender once it has.
fn hello_deadline() -> std::sync::mpsc::Sender<()> {
    let (arrived, waiting) = std::sync::mpsc::channel::<()>();
    std::thread::spawn(move || {
        if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) =
            waiting.recv_timeout(HELLO_DEADLINE)
        {
            eprintln!("attach: no Hello within {HELLO_DEADLINE:?}");
            std::process::exit(1);
        }
    });
    arrived
}

/// A failure of the copy ends the process: attach serves exactly one.
fn fail(failure: &str) -> ! {
    eprintln!("mod failure: {failure}");
    std::process::exit(1);
}

struct Mounted {
    handle: AnyWindowHandle,
    view: Entity<ScriptView>,
    wake: async_channel::Sender<()>,
    frames: async_channel::Receiver<()>,
}

/// Load and mount the mod on a hidden headless window. Its `init` runs here,
/// with the operating connection already in place.
fn mount(
    cx: &mut App,
    runtime: &Rc<ShellRuntime>,
    served: &Served,
    connection: Rc<RefCell<Connection>>,
) -> Result<Mounted> {
    let name = &served.name;
    let policy = Policy::new()
        .with_application(name.clone())
        .with_capabilities(Capabilities::new().storage(true))
        .with_storage_path(served.scratch.join(format!("{name}-storage.json")))
        .with_host_module(host::module(&served.home, connection))?;
    gpui_shell::policy::set_default(policy);
    let app = runtime.load_application(&served.home, &format!("mods/{name}/main.js"))?;
    let (wake, frames) = async_channel::bounded(1);
    let mut mounted = None;
    let handle = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds(
                point(px(0.), px(0.)),
                size(px(800.), px(600.)),
            ))),
            show: false,
            ..Default::default()
        },
        |window, cx| {
            let signal = wake.clone();
            window.set_headless_frame_waker(Rc::new(move || {
                let _ = signal.try_send(());
            }));
            let view = runtime
                .mount_application(&app, window, cx)
                .expect("mount script");
            mounted = Some(view.clone());
            cx.new(|cx| ShellRoot::new(view.into(), window, cx))
        },
    )?;
    Ok(Mounted {
        handle: handle.into(),
        view: mounted.context("script not mounted")?,
        wake,
        frames,
    })
}

/// Drive frames; send each changed one as a publication.
fn frames(
    cx: &mut App,
    runtime: Rc<ShellRuntime>,
    mounted: Mounted,
    served: Served,
    connection: Rc<RefCell<Connection>>,
) {
    let Mounted {
        handle,
        view,
        wake,
        frames,
    } = mounted;
    wake.try_send(()).ok();
    cx.spawn(async move |cx| {
        let _runtime = runtime;
        let Served {
            home,
            scratch,
            name,
            incarnation,
        } = served;
        let mut previous: Option<(u64, serde_json::Value)> = None;
        let mut generation = 0;
        let mut last = Instant::now() - Duration::from_secs(1);
        while frames.recv().await.is_ok() {
            let delay = Duration::from_millis(34).saturating_sub(last.elapsed());
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            last = Instant::now();
            let result = handle.update(
                cx,
                |_, window, cx| -> Result<(bool, Option<serde_json::Value>)> {
                    let (_, again) = window.drive_headless_frame(cx);
                    let state = view.read(cx);
                    if let Some(error) = state.build_error() {
                        bail!("{error}");
                    }
                    let Some(snapshot) = state.snapshot() else {
                        return Ok((again, None));
                    };
                    let changed = match &previous {
                        Some((shell_generation, published))
                            if *shell_generation == snapshot.generation() =>
                        {
                            capture::retained_changed(
                                published,
                                state,
                                cx,
                                window,
                                capture::Destination {
                                    home: &home,
                                    output: &scratch,
                                    incarnation: &incarnation,
                                    revision: generation,
                                },
                            )?
                        }
                        _ => true,
                    };
                    if !changed {
                        return Ok((again, None));
                    }
                    generation += 1;
                    let publish = capture::publish(
                        snapshot,
                        state,
                        cx,
                        window,
                        capture::Destination {
                            home: &home,
                            output: &scratch,
                            incarnation: &incarnation,
                            revision: generation,
                        },
                    )?;
                    previous = Some((snapshot.generation(), publish.clone()));
                    Ok((again, Some(publish)))
                },
            );
            let again = match result {
                Ok(Ok((again, publish))) => {
                    if let Some(publish) = publish
                        && let Err(error) = send(&connection, publish)
                    {
                        fail(&format!("{name}: publish: {error:#}"));
                    }
                    again
                }
                Ok(Err(error)) => fail(&format!("{name}: {error:#}")),
                Err(error) => fail(&format!("{name}: window: {error:#}")),
            };
            if again {
                wake.try_send(()).ok();
            }
        }
    })
    .detach();
}

fn send(connection: &RefCell<Connection>, publish: serde_json::Value) -> Result<()> {
    let publish: wire::Publish =
        serde_json::from_value(publish).context("shell to wire Publish")?;
    connection.borrow_mut().publish(publish)
}

/// Read the renderer's control messages until it goes away.
fn route(
    cx: &mut App,
    inbound: async_channel::Receiver<Inbound>,
    connection: Rc<RefCell<Connection>>,
    handle: AnyWindowHandle,
) {
    cx.spawn(async move |cx| {
        let closed = loop {
            let frame = match inbound.recv().await {
                Ok(Inbound::Frame(frame)) => frame,
                Ok(Inbound::Closed(reason)) => break reason,
                Err(_) => break None,
            };
            let routed = connection.borrow_mut().route(&frame);
            match routed {
                Ok(Routed::Gateway { request_id, result }) => {
                    eprintln!("attach: gateway {request_id} settled: {}", settled(&result));
                }
                Ok(Routed::Device { request_id, result }) => {
                    eprintln!("attach: device {request_id} settled: {}", wire_name(result));
                }
                Ok(Routed::Action(action)) => act(&connection, handle, &action, cx),
                Ok(Routed::Unsupported(kind)) => {
                    eprintln!("attach: ignored an unsupported {kind:?}");
                }
                // An unauthenticated, stale or unknown message changes nothing.
                // Its error may quote the renderer's text, so it is quoted too.
                Err(error) => eprintln!("attach: dropped a message: {:?}", format!("{error:#}")),
            }
        };
        let cancelled = connection.borrow_mut().disconnect();
        for (request_id, failure) in cancelled {
            eprintln!(
                "attach: gateway {request_id} settled: failed {}",
                wire_name(failure)
            );
        }
        match closed {
            None => {
                cx.update(|cx| cx.quit());
            }
            Some(reason) => fail(&format!("connection: {reason}")),
        }
    })
    .detach();
}

fn settled(result: &wire::GatewayResult) -> String {
    match result {
        wire::GatewayResult::Ok {} => "ok".into(),
        wire::GatewayResult::Failed { reason } => format!("failed {}", wire_name(*reason)),
    }
}

/// Dispatch one authenticated Action, then end it. Only key Actions on the
/// focused element are dispatched in this stage.
fn act(
    connection: &RefCell<Connection>,
    handle: AnyWindowHandle,
    action: &wire::Action,
    cx: &mut AsyncApp,
) {
    let refused = match (&action.kind, action.data.key.as_deref()) {
        (wire::ActionKind::Key, Some(key)) => {
            // The window sends a key to the focused element whatever the
            // Action names, so the Action must name that element.
            let target = connection.borrow().key_target(action.pub_rev);
            if target != Some(action.target) {
                Some(format!(
                    "node {} is not the focused element of publication {}",
                    action.target, action.pub_rev.0
                ))
            } else {
                match gpui::Keystroke::parse(key) {
                    Err(error) => Some(format!("key {key:?}: {error:?}")),
                    // The mod's handler runs inside this call; it is where the
                    // handler may retain this Action's permissions.
                    Ok(keystroke) => handle
                        .update(cx, |_, window, cx| window.dispatch_keystroke(keystroke, cx))
                        .err()
                        .map(|error| format!("window: {error:#}")),
                }
            }
        }
        (wire::ActionKind::Key, None) => Some("a key Action without a key".into()),
        (kind, _) => Some(format!("{kind:?} Actions are not dispatched yet")),
    };
    // The callback returned: permissions it did not retain are gone (A12).
    connection.borrow_mut().end_action();
    if let Some(reason) = refused {
        // The event id is the renderer's text: quoted, so it cannot write
        // control characters into this log.
        eprintln!("attach: action {:?} refused: {reason}", action.event_id);
    }
}
