//! One copy's connection to its renderer: the control link that stamps and
//! authenticates envelopes, the A13 gateway and A12 device clients, the
//! transport, and the device replies the mod's async calls wait for.
//! Offline there is no link, and every call that needs the renderer fails
//! explicitly with `no_operating_connection`.
use crate::transport::{Outbound, Transfer};
use anyhow::{Context as _, Result};
use std::collections::{BTreeMap, VecDeque};
use yebisu_mod_runner::{
    CopyLink, DeviceClient, DeviceRefusal, DeviceSend, GatewayClient, GatewaySend, encode_control,
};
use yebisu_mod_wire as wire;
use yebisu_mod_wire::{
    Counter, DeviceOperation, DeviceResult, GatewayFailure, GatewayOperation, GatewayResult,
};

/// How many recent publications an Action may still target.
const TARGETABLE_PUBLICATIONS: usize = 8;

/// What an incoming control message was, after authentication.
pub enum Routed {
    Gateway {
        request_id: String,
        result: GatewayResult,
    },
    Device {
        request_id: String,
        result: DeviceResult,
    },
    /// Now the current event: its permissions may be retained until
    /// [`Connection::end_action`].
    Action(Box<wire::Action>),
    /// A message type this runner does not handle yet.
    Unsupported(wire::MessageKind),
}

struct Live {
    link: CopyLink,
    out: Outbound,
    /// The last data channel used; each transfer takes the next one.
    channel: u32,
}

pub struct Connection {
    live: Option<Live>,
    gateway: GatewayClient,
    device: DeviceClient,
    /// The mod's `exec("open", …)` calls waiting for their DeviceReply.
    waiters: BTreeMap<String, async_channel::Sender<DeviceResult>>,
    /// Recent publications and the node a key Action may target in each.
    published: VecDeque<(Counter, Option<usize>)>,
}

impl Connection {
    fn new(live: Option<Live>) -> Self {
        Self {
            live,
            // The Policy revision the runner executes under; the renderer
            // answers `policy_denied` to any other.
            gateway: GatewayClient::new(Counter(1)),
            device: DeviceClient::new(),
            waiters: BTreeMap::new(),
            published: VecDeque::new(),
        }
    }
    pub fn offline() -> Self {
        Self::new(None)
    }
    /// The operating connection of `link`'s copy, writing to `out`.
    pub fn live(link: CopyLink, out: Outbound) -> Self {
        Self::new(Some(Live {
            link,
            out,
            channel: 0,
        }))
    }

    /// Send a gateway operation, or settle it at once. A call whose arguments
    /// have no wire mapping yet (`None`) still reports a missing connection first.
    pub fn gateway(&mut self, operation: Option<GatewayOperation>) -> Result<(), GatewayFailure> {
        let Some(operation) = operation else {
            return Err(if self.live.is_none() {
                GatewayFailure::NoOperatingConnection
            } else {
                GatewayFailure::Unsupported
            });
        };
        let link = self.live.as_mut().map(|live| &mut live.link);
        match self.gateway.request(link, operation) {
            // The reply settles through `route`; the herdr-app calls themselves
            // return at once and do not wait for it.
            Ok(GatewaySend::Sent { envelope, .. }) => {
                let live = self.live.as_ref().ok_or(GatewayFailure::Cancelled)?;
                let frame = encode_control(&envelope, live.link.limits())
                    .map_err(|_| GatewayFailure::LimitExceeded)?;
                live.out.control(frame);
                Ok(())
            }
            Ok(GatewaySend::Failed(failure)) => Err(failure),
            Err(_) => Err(GatewayFailure::InvalidRequest),
        }
    }

    /// `exec("open", [url])`: spend the current event's OpenUrl permission on
    /// a DeviceRequest (A12). The URL is never opened on the host; the device
    /// confirms the normalized host and answers. The receiver yields that answer.
    pub fn open_url(&mut self, url: &str) -> Result<async_channel::Receiver<DeviceResult>, String> {
        let Some(live) = self.live.as_mut() else {
            return Err(refusal(DeviceRefusal::NoOperatingConnection).into());
        };
        // Only while a tap or key event of this copy is being handled.
        let Some(retained) = self.device.retain(DeviceOperation::OpenUrl) else {
            return Err("no_permission".into());
        };
        match self.device.request(Some(&mut live.link), retained, url) {
            Ok(DeviceSend::Sent {
                request_id,
                envelope,
            }) => {
                let frame =
                    encode_control(&envelope, live.link.limits()).map_err(|e| e.to_string())?;
                live.out.control(frame);
                let (reply, waiting) = async_channel::bounded(1);
                self.waiters.insert(request_id, reply);
                Ok(waiting)
            }
            Ok(DeviceSend::Refused(reason)) => Err(refusal(reason).into()),
            Err(error) => Err(error.to_string()),
        }
    }

    /// Send one publication: PublishBegin, the uncompressed envelope as
    /// numbered chunks on a new data channel, then PublishCommit. Protocol 1
    /// negotiates no compression, so none is applied.
    pub fn publish(&mut self, publish: wire::Publish) -> Result<()> {
        let live = self.live.as_mut().context("no operating connection")?;
        let pub_rev = publish.pub_rev;
        let target = focused_key_node(&publish);
        let envelope = live.link.envelope(publish);
        let bytes = wire::encode_publish(&envelope, &yebisu_modhost::tables())?;
        live.channel = live
            .channel
            .checked_add(1)
            .context("data channels exhausted")?;
        let channel = live.channel;
        let chunks: Vec<_> = bytes.chunks(wire::DATA_CHUNK_BYTES).collect();
        let begin = wire::PublishBegin {
            total_bytes: bytes.len(),
            chunk_count: chunks.len(),
            digest: wire::bytes_digest(&bytes),
            channel,
        };
        live.link.limits().check_publish_begin(&begin)?;
        let mut frames = Vec::with_capacity(chunks.len());
        for (index, chunk) in chunks.into_iter().enumerate() {
            frames.push(
                wire::DataChunk {
                    index: u32::try_from(index)?,
                    bytes: chunk.to_vec(),
                }
                .to_frame(channel)?,
            );
        }
        let digest = begin.digest.clone();
        let begin = live.link.envelope(begin);
        let commit = live.link.envelope(wire::PublishCommit { digest });
        let transfer = Transfer {
            channel,
            begin: encode_control(&begin, live.link.limits())?,
            chunks: frames,
            commit: encode_control(&commit, live.link.limits())?,
        };
        live.out.publish(transfer);
        if self.published.len() == TARGETABLE_PUBLICATIONS {
            self.published.pop_front();
        }
        self.published.push_back((pub_rev, target));
        Ok(())
    }

    /// Authenticate one control frame from the renderer and route it: a reply
    /// settles exactly the request it names, an Action becomes current.
    pub fn route(&mut self, frame: &wire::Frame) -> Result<Routed> {
        let live = self.live.as_ref().context("no operating connection")?;
        Ok(match message_kind(frame, live.link.limits())? {
            wire::MessageKind::GatewayReply => {
                let (request_id, result) = self.gateway.receive(&live.link, frame)?;
                Routed::Gateway { request_id, result }
            }
            wire::MessageKind::DeviceReply => {
                let (request_id, result) = self.device.receive(&live.link, frame)?;
                if let Some(waiting) = self.waiters.remove(&request_id) {
                    // The call may have been dropped with its task; nothing to settle then.
                    let _ = waiting.try_send(result);
                }
                Routed::Device { request_id, result }
            }
            wire::MessageKind::Action => {
                Routed::Action(Box::new(self.device.on_action(&live.link, frame)?))
            }
            other => Routed::Unsupported(other),
        })
    }

    /// The node a key Action may target in publication `pub_rev`: the one
    /// tracking the focused element, which is where a key goes.
    pub fn key_target(&self, pub_rev: Counter) -> Option<usize> {
        self.published
            .iter()
            .find(|(rev, _)| *rev == pub_rev)
            .and_then(|(_, target)| *target)
    }

    /// The Action's callback returned: permissions it did not retain are gone.
    pub fn end_action(&mut self) {
        self.device.end_action();
    }

    /// The connection ended. Waiting device calls fail (their senders drop),
    /// and pending gateway requests settle as `cancelled`.
    pub fn disconnect(&mut self) -> Vec<(String, GatewayFailure)> {
        self.waiters.clear();
        self.device.disconnect();
        if let Some(live) = &self.live {
            live.out.close();
        }
        self.gateway.disconnect()
    }
}

/// The control message's type, read before the typed decode authenticates it.
fn message_kind(frame: &wire::Frame, limits: &wire::NegotiatedLimits) -> Result<wire::MessageKind> {
    anyhow::ensure!(
        frame.channel == 0 && frame.kind == wire::FrameKind::Data,
        "the renderer sent a frame on data channel {}",
        frame.channel
    );
    limits.check_control(frame.payload.len())?;
    let value = wire::strict_json(&frame.payload)?;
    let kind = value
        .get("type")
        .cloned()
        .context("control message without a type")?;
    Ok(serde_json::from_value(kind)?)
}

/// The node that tracks the focused Focus entity and listens for keys, if
/// any. A key Action must target it: the window routes a key to the focused
/// element whatever the Action names.
fn focused_key_node(publish: &wire::Publish) -> Option<usize> {
    let focused: Vec<&wire::EntityRef> = publish
        .entities_full
        .iter()
        .filter(|entity| matches!(entity.state, wire::EntityState::Focus { focused: true, .. }))
        .map(|entity| &entity.r#ref)
        .collect();
    let view = publish.views_full.first()?;
    view.nodes.iter().position(|node| {
        let tracks = node.ops.iter().any(|op| {
            matches!(op, wire::Op::Method { name, args } if name == "track_focus"
                && args.iter().any(|arg| matches!(arg, wire::Argument::Entity(r) if focused.contains(&r))))
        });
        let listens = node
            .ops
            .iter()
            .any(|op| matches!(op, wire::Op::Callback { name, .. } if name == "on_key_down"));
        tracks && listens
    })
}

/// The snake_case name of a refusal, in the style of the wire's failure names.
fn refusal(reason: DeviceRefusal) -> &'static str {
    match reason {
        DeviceRefusal::NoOperatingConnection => "no_operating_connection",
        DeviceRefusal::OtherCopy => "other_copy",
        DeviceRefusal::InvalidUrl => "invalid_url",
        DeviceRefusal::Invalid => "invalid_request",
    }
}
