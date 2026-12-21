//! `yebisu-modhost attach --proto 1` end to end: the real binary on one side
//! of stdin and stdout, the renderer core (handshake, publication adoption,
//! command gateway, device permission ledger) on the other, speaking the
//! framed wire. Nothing between them is simulated except the device's
//! monotonic clock, which the renderer core takes as an argument.
use std::{
    fs,
    io::Read,
    path::Path,
    process::{Child, ChildStdin, Command, ExitStatus, Stdio},
    sync::mpsc,
    thread::JoinHandle,
    time::{Duration, Instant},
};
use yebisu_mod_renderer as renderer;
use yebisu_mod_runner as runner;
use yebisu_mod_wire as wire;
use yebisu_mod_wire::{
    Counter, DeviceOperation, DeviceResult, GatewayFailure, GatewayOperation, GatewayResult,
};

/// The host fingerprint the renderer verified over SSH.
const HOST: &str = "SHA256:verified-by-ssh";
const CLIENT: &str = "test-renderer";
/// The one command the renderer's Policy lets `run` start.
const ALLOWED: &str = "allowed.command";
/// A command outside that Policy.
const DENIED: &str = "not.allowed";
const URL: &str = "https://example.com/";
/// How long one step may take before the test fails with what it saw.
const STEP: Duration = Duration::from_secs(90);

fn id(n: u8) -> wire::Id128 {
    wire::Id128::new(format!("{n:032x}")).unwrap()
}

fn spawn(home: &Path, state: &Path) -> Child {
    Command::new(env!("CARGO_BIN_EXE_yebisu-modhost"))
        .args(["attach", "--proto", "1"])
        .arg(home)
        .arg(state)
        .arg("attach")
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap()
}

fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let module = root.path().join("home/mods/attach");
    fs::create_dir_all(&module).unwrap();
    fs::write(
        module.join("main.js"),
        include_str!("fixtures/attach/main.js"),
    )
    .unwrap();
    root
}

/// The renderer's Hello, offering `digests`. Before HelloAck the renderer
/// knows neither boot nor epoch; the nonce stands in for both.
fn hello(digests: wire::Digests) -> (renderer::ClientHandshake, wire::Frame) {
    let nonce = id(7);
    let client = renderer::ClientHandshake::new(
        CLIENT.into(),
        nonce.clone(),
        digests,
        vec![],
        wire::NegotiatedLimits::default(),
    )
    .unwrap();
    let envelope = wire::Envelope::new(
        wire::Session {
            host: HOST.into(),
            boot: nonce.clone(),
            client: CLIENT.into(),
            epoch: nonce,
        },
        wire::Scope::Session {},
        Counter(1),
        "hello".into(),
        Counter(1),
        client.hello().clone(),
    );
    let frame = runner::encode_control(&envelope, &wire::NegotiatedLimits::default()).unwrap();
    (client, frame)
}

/// The renderer side of one attach connection.
struct Renderer {
    child: Child,
    stdin: Option<ChildStdin>,
    frames: mpsc::Receiver<wire::Frame>,
    stderr: Option<JoinHandle<String>>,
    context: wire::ReceiveContext,
    limits: wire::NegotiatedLimits,
    receiver: renderer::CopyReceiver,
    gateway: renderer::Gateway,
    ledger: renderer::DevicePermissions,
    host: wire::ResourceLedger,
    app: wire::ResourceLedger,
    /// Each GatewayRequest answered: request ID, command and result.
    answered: Vec<(String, String, GatewayResult)>,
    device_requests: Vec<wire::Envelope<wire::DeviceRequest>>,
    seq: u64,
    tokens: u8,
}

impl Renderer {
    /// Start the binary and complete the handshake.
    fn attach(home: &Path, state: &Path) -> Self {
        let mut child = spawn(home, state);
        let mut stdin = child.stdin.take().unwrap();
        let mut stdout = child.stdout.take().unwrap();
        let mut errors = child.stderr.take().unwrap();
        let (sender, frames) = mpsc::channel();
        std::thread::spawn(move || {
            while let Ok(frame) = wire::Frame::read_from(&mut stdout) {
                if sender.send(frame).is_err() {
                    break;
                }
            }
        });
        let stderr = std::thread::spawn(move || {
            let mut text = String::new();
            let _ = errors.read_to_string(&mut text);
            text
        });
        let tables = yebisu_modhost::tables();
        let (client, frame) = hello(tables.digests().unwrap());
        frame.write_to(&mut stdin).unwrap();
        let ack = frames.recv_timeout(STEP).expect("HelloAck");
        assert_eq!(ack.channel, 0);
        let ack: wire::Envelope<wire::HelloAck> = wire::decode(&ack.payload).unwrap();
        let negotiated = client.accept(&ack.body).unwrap();
        // Every later envelope carries this session: the host and client the
        // renderer named, the boot and epoch the runner chose.
        assert_eq!(
            ack.session,
            wire::Session {
                host: HOST.into(),
                boot: negotiated.boot.clone(),
                client: CLIENT.into(),
                epoch: negotiated.epoch.clone(),
            }
        );
        assert_eq!(negotiated.copies.len(), 1);
        let copy = negotiated.copies[0].clone();
        assert_eq!(copy.id, "attach");
        let context = negotiated
            .context(HOST.into(), CLIENT.into(), &copy, ack.owner_fence)
            .unwrap();
        let limits = negotiated.limits.clone();
        let mut gateway = renderer::Gateway::new(renderer::GatewayPolicy {
            rev: Counter(1),
            commands: [ALLOWED.to_owned()].into(),
            agent_order: false,
        });
        gateway.set_operating(true);
        Self {
            child,
            stdin: Some(stdin),
            frames,
            stderr: Some(stderr),
            receiver: renderer::CopyReceiver::new(context.clone(), limits.clone(), tables).unwrap(),
            host: wire::ResourceLedger::negotiated(&limits).unwrap(),
            app: wire::ResourceLedger::negotiated(&limits).unwrap(),
            context,
            limits,
            gateway,
            ledger: renderer::DevicePermissions::new(Counter(1), false),
            answered: Vec::new(),
            device_requests: Vec::new(),
            seq: 0,
            tokens: 100,
        }
    }

    fn send(&mut self, frame: &wire::Frame) {
        frame.write_to(self.stdin.as_mut().unwrap()).unwrap();
    }
    fn envelope<T: wire::Payload>(&mut self, body: T) -> wire::Envelope<T> {
        self.seq += 1;
        wire::Envelope::new(
            self.context.session.clone(),
            self.context.scope.clone(),
            self.context.owner_fence,
            format!("renderer-{}", self.seq),
            Counter(self.seq),
            body,
        )
    }
    fn reply<T: wire::Payload>(&mut self, body: T) {
        let envelope = self.envelope(body);
        let frame = runner::encode_control(&envelope, &self.limits).unwrap();
        self.send(&frame);
    }

    /// Handle one frame from the runner as the renderer does.
    fn handle(&mut self, frame: wire::Frame) {
        if frame.channel != 0 {
            // A chunk of the publication in transfer. Its credit goes back
            // once it is in the transfer's reservation.
            self.receiver.push_publish_frame(&frame).unwrap();
            let credit = u32::try_from(frame.payload.len()).unwrap();
            self.send(&wire::Frame {
                channel: frame.channel,
                kind: wire::FrameKind::Credit,
                payload: credit.to_le_bytes().to_vec(),
            });
            return;
        }
        self.receiver.check_control(&frame.payload).unwrap();
        let message = wire::strict_json(&frame.payload).unwrap();
        match message["type"].as_str().unwrap() {
            "GatewayRequest" => {
                let request: wire::Envelope<wire::GatewayRequest> =
                    wire::decode(&frame.payload).unwrap();
                let (reply, _) = self.gateway.handle(&request, &self.context, 0);
                let command = match &request.body.operation {
                    GatewayOperation::Run { command, .. } => command.clone(),
                    other => format!("{other:?}"),
                };
                self.answered
                    .push((reply.request_id.clone(), command, reply.result.clone()));
                self.reply(reply);
            }
            "PublishBegin" => {
                let begin = wire::decode(&frame.payload).unwrap();
                self.receiver.begin_publish(&begin).unwrap();
            }
            "PublishCommit" => {
                let commit = wire::decode(&frame.payload).unwrap();
                self.receiver
                    .commit_publish(
                        &commit,
                        &renderer::Uncompressed,
                        &mut renderer::SharedScopes {
                            host: &mut self.host,
                            app: &mut self.app,
                        },
                    )
                    .unwrap();
            }
            "DeviceRequest" => self
                .device_requests
                .push(wire::decode(&frame.payload).unwrap()),
            other => panic!("unexpected {other} from the runner"),
        }
    }

    /// Handle frames until `done` holds.
    fn until(&mut self, what: &str, done: impl Fn(&Self) -> bool) {
        let deadline = Instant::now() + STEP;
        while !done(self) {
            let left = deadline.saturating_duration_since(Instant::now());
            match self.frames.recv_timeout(left) {
                Ok(frame) => self.handle(frame),
                Err(error) => self.fail(&format!("{what}: {error}")),
            }
        }
    }
    fn fail(&mut self, what: &str) -> ! {
        let _ = self.child.kill();
        let stderr = self.stderr.take().map(|s| s.join().unwrap());
        panic!(
            "{what}\nadopted texts: {:?}\ngateway: {:?}\nrunner stderr:\n{}",
            self.texts(),
            self.answered,
            stderr.unwrap_or_default()
        );
    }

    fn texts(&self) -> Vec<String> {
        self.receiver
            .adopted()
            .map(|publish| {
                publish
                    .views_full
                    .iter()
                    .flat_map(|view| view.nodes.iter().filter_map(|node| node.text.clone()))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn shows(&self, text: &str) -> bool {
        self.texts().iter().any(|t| t == text)
    }
    /// The node tracking the focused element in the adopted publication.
    fn focused(&self) -> Option<usize> {
        let publish = self.receiver.adopted()?;
        let focused: Vec<&wire::EntityRef> = publish
            .entities_full
            .iter()
            .filter(|e| matches!(e.state, wire::EntityState::Focus { focused: true, .. }))
            .map(|e| &e.r#ref)
            .collect();
        publish.views_full.first()?.nodes.iter().position(|node| {
            node.ops.iter().any(|op| {
                matches!(op, wire::Op::Method { name, args } if name == "track_focus"
                    && args.iter().any(|a| matches!(a, wire::Argument::Entity(r) if focused.contains(&r))))
            })
        })
    }

    /// The user presses `key` on the focused element at device time
    /// `now_ms`: the device issues this event's OpenUrl permission and sends
    /// the Action that carries it.
    fn press(&mut self, key: &str, event: &str, now_ms: u64) {
        let target = self.focused().expect("a focused element");
        let publish = self.receiver.adopted().unwrap();
        let (pub_rev, generation) = (publish.pub_rev, publish.views_full[0].generation);
        let mut token = self.tokens;
        let permissions = self
            .ledger
            .issue(
                &self.context,
                wire::ActionKind::Key,
                event,
                &[DeviceOperation::OpenUrl],
                now_ms,
                || {
                    token += 1;
                    id(token)
                },
            )
            .unwrap();
        self.tokens = token;
        let mut action = wire::Action {
            op_seq: Counter(self.seq + 1),
            event_id: event.into(),
            after_local_seq: Counter(0),
            pub_rev,
            generation,
            lease_id: "lease".into(),
            target,
            kind: wire::ActionKind::Key,
            data: wire::ActionData {
                key: Some(key.into()),
                text: None,
                point: None,
                value: None,
                row_key: None,
                permissions,
            },
            digest: wire::bytes_digest(b""),
        };
        action.digest = wire::canonical_digest(&action, "digest").unwrap();
        let envelope = self.envelope(action);
        self.ledger.sent(&envelope).unwrap();
        let frame = runner::encode_control(&envelope, &self.limits).unwrap();
        self.send(&frame);
    }

    /// Answer the runner's next DeviceRequest as the device does at `now_ms`.
    fn answer_device(&mut self, now_ms: u64) -> (DeviceResult, Option<renderer::DeviceEffect>) {
        self.until("a DeviceRequest", |r| !r.device_requests.is_empty());
        let request = self.device_requests.remove(0);
        let (reply, effect) = self.ledger.handle(&request, &self.context, now_ms);
        let result = reply.result;
        self.reply(reply);
        (result, effect)
    }

    /// Close the connection; the runner's exit status and stderr.
    fn close(&mut self) -> (ExitStatus, String) {
        drop(self.stdin.take());
        let deadline = Instant::now() + STEP;
        let status = loop {
            if let Some(status) = self.child.try_wait().unwrap() {
                break status;
            }
            if Instant::now() > deadline {
                self.fail("the runner did not exit after the connection closed");
            }
            std::thread::sleep(Duration::from_millis(20));
        };
        (status, self.stderr.take().unwrap().join().unwrap())
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn a_renderer_drives_attach_from_hello_to_a_permission_expiry() {
    let root = fixture();
    let mut r = Renderer::attach(&root.path().join("home"), &root.path().join("state"));

    // Hello to an accepted publication: the renderer core adopted a frame.
    r.until("the first accepted publication", |r| r.focused().is_some());

    // Gateway: the mod's init sent both calls. The renderer's Policy accepts
    // the allowed command (the positive control) and refuses the other.
    r.until("both gateway requests", |r| r.answered.len() == 2);
    let result = |command: &str| {
        r.answered
            .iter()
            .find(|(_, c, _)| c == command)
            .map(|(id, _, result)| (id.clone(), result.clone()))
            .unwrap()
    };
    let (allowed, accepted) = result(ALLOWED);
    let (denied, refused) = result(DENIED);
    assert_eq!(accepted, GatewayResult::Ok {});
    assert_eq!(
        refused,
        GatewayResult::Failed {
            reason: GatewayFailure::PolicyDenied
        },
        "a command outside the renderer's Policy"
    );
    r.until("the mod's calls returned", |r| {
        r.shows(&format!("gateway={ALLOWED}=sent,{DENIED}=sent"))
    });

    // Device: a key at 1,000 ms, spent at 1,200 ms, within the second (the
    // positive control). The mod sees the open succeed.
    r.press("o", "key-1", 1_000);
    let (result, effect) = r.answer_device(1_200);
    assert_eq!(result, DeviceResult::Ok);
    assert_eq!(
        effect,
        Some(renderer::DeviceEffect::OpenUrl {
            url: URL.into(),
            host: "example.com".into()
        })
    );
    r.until("the mod saw the open succeed", |r| r.shows("opens=[ok]"));

    // A key at 2,000 ms, spent at 3,500 ms: the permission expired.
    r.press("o", "key-2", 2_000);
    let (result, effect) = r.answer_device(3_500);
    assert_eq!(
        result,
        DeviceResult::Expired,
        "a permission spent 1.5 s after its key event"
    );
    assert_eq!(effect, None);
    r.until("the mod saw the expiry", |r| {
        r.texts()
            .iter()
            .any(|t| t.starts_with("opens=[ok][") && t.contains("exec: open: expired"))
    });

    let (status, stderr) = r.close();
    assert!(status.success(), "{stderr}");
    // The binary routed each reply to the request that waited for it.
    for line in [
        format!("attach: gateway {allowed} settled: ok"),
        format!("attach: gateway {denied} settled: failed policy_denied"),
        "settled: ok".to_owned(),
        "settled: expired".to_owned(),
    ] {
        assert!(stderr.contains(&line), "missing {line:?} in:\n{stderr}");
    }
}

#[test]
fn a_hello_with_other_tables_is_refused_before_the_mod_loads() {
    let root = fixture();
    let mut child = spawn(&root.path().join("home"), &root.path().join("state"));
    let other = wire::bytes_digest(b"other tables");
    let (_, frame) = hello(wire::Digests {
        style: other.clone(),
        component: other.clone(),
        op: other.clone(),
        entity: other.clone(),
        command: other,
    });
    frame.write_to(child.stdin.as_mut().unwrap()).unwrap();
    // Closing stdin ends a runner that wrongly accepted, so this cannot hang.
    let output = child.wait_with_output().unwrap();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{stderr}");
    assert!(output.stdout.is_empty(), "no HelloAck, no frame");
    assert!(stderr.contains("Hello refused"), "{stderr}");
    assert!(stderr.contains("DigestMismatch"), "{stderr}");
}
