//! An in-process "radio" for tests: a hub where links between nodes can be
//! switched on and off to model people walking in and out of range.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use leap_core::{LeapError, NodeId, Result};

use crate::{LinkKind, Transport};

#[derive(Default)]
struct HubState {
    links: HashSet<(NodeId, NodeId)>,
    inbox: HashMap<NodeId, VecDeque<(NodeId, Vec<u8>)>>,
    frames_sent: u64,
    bytes_sent: u64,
}

#[derive(Clone, Default)]
pub struct MemoryHub(Arc<Mutex<HubState>>);

fn key(a: NodeId, b: NodeId) -> (NodeId, NodeId) {
    if a <= b {
        (a, b)
    } else {
        (b, a)
    }
}

impl MemoryHub {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn transport(&self, id: NodeId) -> MemoryTransport {
        self.0.lock().unwrap().inbox.entry(id).or_default();
        MemoryTransport {
            hub: self.clone(),
            id,
        }
    }
    pub fn connect(&self, a: NodeId, b: NodeId) {
        self.0.lock().unwrap().links.insert(key(a, b));
    }
    pub fn disconnect(&self, a: NodeId, b: NodeId) {
        self.0.lock().unwrap().links.remove(&key(a, b));
    }
    pub fn disconnect_all(&self) {
        self.0.lock().unwrap().links.clear();
    }
    /// (frames, bytes) sent across the hub so far.
    pub fn stats(&self) -> (u64, u64) {
        let s = self.0.lock().unwrap();
        (s.frames_sent, s.bytes_sent)
    }
}

pub struct MemoryTransport {
    hub: MemoryHub,
    id: NodeId,
}

impl Transport for MemoryTransport {
    fn kind(&self) -> LinkKind {
        LinkKind::BluetoothData
    }
    fn local_id(&self) -> NodeId {
        self.id
    }
    fn neighbors(&self) -> Vec<NodeId> {
        let s = self.hub.0.lock().unwrap();
        let mut v: Vec<NodeId> = s
            .links
            .iter()
            .filter_map(|(a, b)| {
                if *a == self.id {
                    Some(*b)
                } else if *b == self.id {
                    Some(*a)
                } else {
                    None
                }
            })
            .collect();
        v.sort();
        v
    }
    fn send(&self, to: NodeId, frame: &[u8]) -> Result<()> {
        let mut s = self.hub.0.lock().unwrap();
        if !s.links.contains(&key(self.id, to)) {
            return Err(LeapError::Io("not connected".into()));
        }
        s.frames_sent += 1;
        s.bytes_sent += frame.len() as u64;
        s.inbox
            .entry(to)
            .or_default()
            .push_back((self.id, frame.to_vec()));
        Ok(())
    }
    fn poll(&self) -> Vec<(NodeId, Vec<u8>)> {
        let mut s = self.hub.0.lock().unwrap();
        s.inbox
            .get_mut(&self.id)
            .map(|q| q.drain(..).collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn link_up_down() {
        let hub = MemoryHub::new();
        let (a, b) = (NodeId::from_index(1), NodeId::from_index(2));
        let ta = hub.transport(a);
        let tb = hub.transport(b);
        assert!(ta.send(b, b"x").is_err());
        hub.connect(a, b);
        assert_eq!(ta.neighbors(), vec![b]);
        ta.send(b, b"hi").unwrap();
        assert_eq!(tb.poll(), vec![(a, b"hi".to_vec())]);
        hub.disconnect(a, b);
        assert!(ta.send(b, b"x").is_err());
    }
}
