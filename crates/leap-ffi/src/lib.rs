//! The bridge the phone apps call. It wraps one `LeapNode` behind a mutex and
//! turns Rust types into plain strings, numbers and byte arrays that UniFFI can
//! hand to Kotlin and Swift.
//!
//! The app owns the radio (Nearby Connections on Android, MultipeerConnectivity
//! on iOS). It tells the engine when a peer appears or leaves, passes every
//! received frame to `on_frame`, and sends whatever `drain_for` returns. All
//! routing, encryption, storage and acknowledgement logic stays in Rust.

use std::sync::{Arc, Mutex};

use leap_core::{MessageId, NodeId, SystemClock};
use leap_identity::Identity;
use leap_node::{Content, Event, LeapNode, NodeConfig, Status};

uniffi::setup_scaffolding!();

#[derive(Debug, uniffi::Error)]
pub enum FfiError {
    Invalid { message: String },
}

impl std::fmt::Display for FfiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FfiError::Invalid { message } => f.write_str(message),
        }
    }
}

impl std::error::Error for FfiError {}

impl From<leap_core::LeapError> for FfiError {
    fn from(e: leap_core::LeapError) -> Self {
        FfiError::Invalid {
            message: e.to_string(),
        }
    }
}

type R<T> = Result<T, FfiError>;

/// Delivery state of one of our messages, as the chat screen shows it.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum MessageState {
    Queued,
    Sent { copies_out: u32 },
    Delivered { at_ms: u64 },
    Expired,
    Unknown,
}

/// Something the app should react to.
#[derive(Debug, Clone, uniffi::Enum)]
pub enum EngineEvent {
    TextReceived {
        from: String,
        message_id: String,
        text: String,
        hops: u32,
    },
    LocationReceived {
        from: String,
        message_id: String,
        lat: f64,
        lon: f64,
        accuracy_m: f64,
    },
    MediaProgress {
        from: String,
        media_id: String,
        original_progress: f64,
    },
    Delivered {
        message_id: String,
    },
    Expired {
        message_id: String,
    },
    Dropped {
        from: String,
        reason: String,
    },
}

#[derive(uniffi::Object)]
pub struct LifelinkEngine {
    node: Mutex<LeapNode>,
    identity_secret: Vec<u8>,
}

fn node_id(s: &str) -> R<NodeId> {
    Ok(NodeId::from_hex(s)?)
}

fn message_id(s: &str) -> R<MessageId> {
    Ok(MessageId::from_hex(s)?)
}

fn convert(events: Vec<Event>) -> Vec<EngineEvent> {
    events
        .into_iter()
        .filter_map(|e| match e {
            Event::Received {
                from,
                id,
                content,
                hops,
            } => match content {
                Content::Text(text) => Some(EngineEvent::TextReceived {
                    from: from.to_hex(),
                    message_id: id.to_hex(),
                    text,
                    hops,
                }),
                Content::Location {
                    lat,
                    lon,
                    accuracy_m,
                } => Some(EngineEvent::LocationReceived {
                    from: from.to_hex(),
                    message_id: id.to_hex(),
                    lat,
                    lon,
                    accuracy_m,
                }),
                // Media arrives as MediaProgress events; manifests and chunks are internal.
                _ => None,
            },
            Event::MediaProgress {
                from,
                media_id,
                original_progress,
                ..
            } => Some(EngineEvent::MediaProgress {
                from: from.to_hex(),
                media_id: hex::encode(media_id),
                original_progress,
            }),
            Event::Delivered { id } => Some(EngineEvent::Delivered {
                message_id: id.to_hex(),
            }),
            Event::Expired { id } => Some(EngineEvent::Expired {
                message_id: id.to_hex(),
            }),
            Event::Dropped { from, reason } => Some(EngineEvent::Dropped {
                from: from.to_hex(),
                reason,
            }),
        })
        .collect()
}

#[uniffi::export]
impl LifelinkEngine {
    /// A new identity. Store `identity_secret()` in the Android Keystore or iOS
    /// Keychain and use `restore` next launch.
    #[uniffi::constructor]
    pub fn create(display_name: String) -> Arc<Self> {
        Self::wrap(Identity::generate(&display_name))
    }

    #[uniffi::constructor]
    pub fn restore(secret: Vec<u8>, display_name: String) -> R<Arc<Self>> {
        let secret: [u8; 64] = secret
            .as_slice()
            .try_into()
            .map_err(|_| FfiError::Invalid {
                message: "identity secret must be 64 bytes".into(),
            })?;
        Ok(Self::wrap(Identity::import_secret(&secret, &display_name)))
    }

    pub fn identity_secret(&self) -> Vec<u8> {
        self.identity_secret.clone()
    }

    pub fn node_id(&self) -> String {
        self.node.lock().unwrap().id().to_hex()
    }

    pub fn display_name(&self) -> String {
        self.node.lock().unwrap().display_name().to_string()
    }

    /// Text to show as a QR code so a friend can add this phone.
    pub fn contact_card(&self) -> String {
        self.node.lock().unwrap().contact_card()
    }

    pub fn add_contact(&self, card: String, verified: bool) -> R<String> {
        Ok(self
            .node
            .lock()
            .unwrap()
            .add_contact(&card, verified)?
            .to_hex())
    }

    /// The name a contact chose for themselves (from their card), if known.
    pub fn contact_name(&self, node: String) -> R<Option<String>> {
        let id = node_id(&node)?;
        Ok(self
            .node
            .lock()
            .unwrap()
            .contacts()
            .get(&id)
            .map(|c| c.public.display_name.clone()))
    }

    pub fn send_text(&self, to: String, text: String) -> R<String> {
        let to = node_id(&to)?;
        Ok(self.node.lock().unwrap().send_text(to, &text)?.to_hex())
    }

    pub fn send_location(&self, to: String, lat: f64, lon: f64, accuracy_m: f64) -> R<String> {
        let to = node_id(&to)?;
        Ok(self
            .node
            .lock()
            .unwrap()
            .send_location(to, lat, lon, accuracy_m)?
            .to_hex())
    }

    pub fn message_state(&self, message_id_hex: String) -> R<MessageState> {
        let id = message_id(&message_id_hex)?;
        Ok(match self.node.lock().unwrap().status(&id) {
            Some(Status::Queued) => MessageState::Queued,
            Some(Status::Sent { copies_out }) => MessageState::Sent { copies_out },
            Some(Status::Delivered { at_ms }) => MessageState::Delivered { at_ms },
            Some(Status::Expired) => MessageState::Expired,
            None => MessageState::Unknown,
        })
    }

    /// Call when the radio sees a LIFELINK peer (or refreshes its signal).
    pub fn on_neighbor(&self, peer: String, rssi_dbm: f64) -> R<()> {
        let peer = node_id(&peer)?;
        self.node.lock().unwrap().on_neighbor(peer, rssi_dbm);
        Ok(())
    }

    pub fn on_neighbor_lost(&self, peer: String) -> R<()> {
        let peer = node_id(&peer)?;
        self.node.lock().unwrap().on_neighbor_lost(&peer);
        Ok(())
    }

    /// "Sparse", "Normal", "Crowded" or "Extreme" (Crowd Mode indicator).
    pub fn crowd_level(&self) -> String {
        format!("{:?}", self.node.lock().unwrap().crowd_level())
    }

    /// First frame to send when a connection opens.
    pub fn hello(&self) -> Vec<u8> {
        self.node.lock().unwrap().hello()
    }

    /// Frames to send to `peer` now, most urgent first, within `budget_bytes`.
    pub fn drain_for(&self, peer: String, budget_bytes: u32) -> R<Vec<Vec<u8>>> {
        let peer = node_id(&peer)?;
        Ok(self
            .node
            .lock()
            .unwrap()
            .drain_for(peer, budget_bytes as usize))
    }

    /// Pass every frame the radio received from `from`.
    pub fn on_frame(&self, from: String, frame: Vec<u8>) -> R<Vec<EngineEvent>> {
        let from = node_id(&from)?;
        Ok(convert(self.node.lock().unwrap().on_frame(from, &frame)))
    }

    /// Call about once a second: expiry and housekeeping.
    pub fn tick(&self) -> Vec<EngineEvent> {
        convert(self.node.lock().unwrap().tick())
    }
}

impl LifelinkEngine {
    fn wrap(identity: Identity) -> Arc<Self> {
        let secret = identity.export_secret().to_vec();
        Arc::new(LifelinkEngine {
            node: Mutex::new(LeapNode::new(
                identity,
                Arc::new(SystemClock),
                NodeConfig::default(),
            )),
            identity_secret: secret,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two engines talking through the same calls the apps make.
    #[test]
    fn two_phones_exchange_text_and_ack() {
        let a = LifelinkEngine::create("Asha".into());
        let b = LifelinkEngine::create("Ben".into());
        let b_id = a.add_contact(b.contact_card(), true).unwrap();
        let a_id = b.add_contact(a.contact_card(), true).unwrap();
        assert_eq!(
            a.contact_name(b_id.clone()).unwrap().as_deref(),
            Some("Ben")
        );
        let mid = a.send_text(b_id.clone(), "meet at gate 3".into()).unwrap();
        assert!(matches!(
            a.message_state(mid.clone()).unwrap(),
            MessageState::Queued
        ));

        a.on_neighbor(b_id.clone(), -60.0).unwrap();
        b.on_neighbor(a_id.clone(), -60.0).unwrap();
        b.on_frame(a_id.clone(), a.hello()).unwrap();
        a.on_frame(b_id.clone(), b.hello()).unwrap();

        let mut got = Vec::new();
        for _ in 0..3 {
            for f in a.drain_for(b_id.clone(), 64_000).unwrap() {
                got.extend(b.on_frame(a_id.clone(), f).unwrap());
            }
            for f in b.drain_for(a_id.clone(), 64_000).unwrap() {
                got.extend(a.on_frame(b_id.clone(), f).unwrap());
            }
        }
        assert!(got.iter().any(
            |e| matches!(e, EngineEvent::TextReceived { text, .. } if text == "meet at gate 3")
        ));
        assert!(got
            .iter()
            .any(|e| matches!(e, EngineEvent::Delivered { message_id } if *message_id == mid)));
        assert!(matches!(
            a.message_state(mid).unwrap(),
            MessageState::Delivered { .. }
        ));
    }

    #[test]
    fn identity_survives_restart() {
        let a = LifelinkEngine::create("Asha".into());
        let again = LifelinkEngine::restore(a.identity_secret(), "Asha".into()).unwrap();
        assert_eq!(a.node_id(), again.node_id());
        assert!(LifelinkEngine::restore(vec![1, 2, 3], "x".into()).is_err());
    }
}
