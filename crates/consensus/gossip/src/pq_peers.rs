//! Expected and authenticated post-quantum identities of consensus peers.

use std::{
    collections::HashMap,
    num::NonZeroUsize,
    sync::{Arc, Mutex},
};

use alloy_primitives::B256;
use base_common_pq::PqScheme;
use libp2p::PeerId;
use lru::LruCache;

/// A peer's post-quantum identity, authenticated by `/base/pq-transport/1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PqPeer {
    /// The peer identity's root scheme.
    pub scheme: PqScheme,
    /// The peer's `PqNodeId`.
    pub node_id: B256,
}

/// The `PqNodeId` a peer's ENR advertised, with the ENR's sequence number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PqExpectation {
    /// The advertised `PqNodeId`.
    pub node_id: B256,
    /// The sequence number of the ENR that advertised it.
    pub enr_seq: u64,
}

/// Post-quantum peer identities shared between the swarm's connection upgrades and the
/// [`crate::GossipDriver`].
///
/// Discovery registers the `PqNodeId` each dialed ENR advertises; the handshake then requires a
/// peer with an expectation to authenticate exactly that identity, so neither a different PQ key
/// nor a classical Noise fallback is accepted. Authenticated identities are kept until the peer's
/// last connection closes.
#[derive(Debug, Clone)]
pub struct PqPeerBook {
    expected: Arc<Mutex<LruCache<PeerId, PqExpectation>>>,
    authenticated: Arc<Mutex<HashMap<PeerId, PqPeer>>>,
}

impl Default for PqPeerBook {
    fn default() -> Self {
        Self {
            expected: Arc::new(Mutex::new(LruCache::new(Self::MAX_EXPECTATIONS))),
            authenticated: Default::default(),
        }
    }
}

impl PqPeerBook {
    /// Bound on remembered ENR expectations, so discovery cannot grow the book without limit.
    pub const MAX_EXPECTATIONS: NonZeroUsize = NonZeroUsize::new(4_096).unwrap();

    /// Records that `peer`'s ENR with sequence number `enr_seq` advertised `node_id`, unless an
    /// ENR with a higher sequence number was already recorded.
    pub fn expect(&self, peer: PeerId, node_id: B256, enr_seq: u64) {
        let mut expected = self.expected.lock().expect("the pq peer book is never poisoned");
        if expected.peek(&peer).is_none_or(|current| current.enr_seq <= enr_seq) {
            expected.put(peer, PqExpectation { node_id, enr_seq });
        }
    }

    /// The `PqNodeId` `peer` must authenticate, if its ENR advertised one.
    pub fn expected(&self, peer: &PeerId) -> Option<B256> {
        self.expected
            .lock()
            .expect("the pq peer book is never poisoned")
            .peek(peer)
            .map(|expectation| expectation.node_id)
    }

    /// Records the identity `peer` authenticated.
    pub fn authenticate(&self, peer: PeerId, identity: PqPeer) {
        self.authenticated
            .lock()
            .expect("the pq peer book is never poisoned")
            .insert(peer, identity);
    }

    /// The identity `peer` authenticated on a live connection, if any.
    pub fn authenticated(&self, peer: &PeerId) -> Option<PqPeer> {
        self.authenticated.lock().expect("the pq peer book is never poisoned").get(peer).copied()
    }

    /// Every peer with a live PQ-authenticated connection.
    pub fn authenticated_peers(&self) -> HashMap<PeerId, PqPeer> {
        self.authenticated.lock().expect("the pq peer book is never poisoned").clone()
    }

    /// Forgets `peer`'s authenticated identity once its last connection has closed.
    pub fn disconnected(&self, peer: &PeerId) {
        self.authenticated.lock().expect("the pq peer book is never poisoned").remove(peer);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_enr_replaces_the_expectation_and_an_older_one_does_not() {
        let book = PqPeerBook::default();
        let peer = PeerId::random();
        assert_eq!(book.expected(&peer), None);

        book.expect(peer, B256::repeat_byte(1), 5);
        book.expect(peer, B256::repeat_byte(2), 4);
        assert_eq!(book.expected(&peer), Some(B256::repeat_byte(1)));
        book.expect(peer, B256::repeat_byte(3), 6);
        assert_eq!(book.expected(&peer), Some(B256::repeat_byte(3)));
    }

    #[test]
    fn authenticated_identities_are_forgotten_on_disconnect() {
        let book = PqPeerBook::default();
        let peer = PeerId::random();
        let identity = PqPeer { scheme: PqScheme::Falcon512, node_id: B256::repeat_byte(9) };
        book.authenticate(peer, identity);
        assert_eq!(book.authenticated(&peer), Some(identity));
        assert_eq!(book.authenticated_peers(), HashMap::from([(peer, identity)]));
        book.disconnected(&peer);
        assert_eq!(book.authenticated(&peer), None);
    }
}
