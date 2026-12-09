//! Expected and authenticated post-quantum identities of consensus peers.

use std::{
    collections::{BTreeMap, HashMap, hash_map::Entry},
    num::NonZeroUsize,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicU64, Ordering},
    },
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
/// A peer with an expected `PqNodeId` must authenticate exactly that identity, so neither a
/// different PQ key nor a classical Noise fallback is accepted. Expectations come from three
/// places, consulted in this order:
///
/// 1. Pins from trusted-peer ENRs, fixed at startup and never replaced or evicted.
/// 2. Pending expectations of ENRs being dialed, kept until the dial settles
///    ([`Self::settle`]), so no amount of discovery can evict one mid-handshake.
/// 3. The settled history, bounded to [`Self::MAX_EXPECTATIONS`] least recently used peers.
///
/// Authenticated identities are held by [`PqPeerLease`]s, one per live connection, so a peer's
/// identity disappears exactly when its last authenticated connection is dropped, whether or not
/// the connection ever reached the swarm.
#[derive(Debug, Clone)]
pub struct PqPeerBook {
    pinned: Arc<Mutex<HashMap<PeerId, B256>>>,
    pending: Arc<Mutex<HashMap<PeerId, PqExpectation>>>,
    settled: Arc<Mutex<LruCache<PeerId, PqExpectation>>>,
    leases: Arc<Mutex<HashMap<PeerId, BTreeMap<u64, PqPeer>>>>,
    next_connection: Arc<AtomicU64>,
}

/// One live connection's authenticated identity in a [`PqPeerBook`], released on drop.
#[derive(Debug)]
pub struct PqPeerLease {
    leases: Arc<Mutex<HashMap<PeerId, BTreeMap<u64, PqPeer>>>>,
    peer: PeerId,
    connection: u64,
}

impl Default for PqPeerBook {
    fn default() -> Self {
        Self::with_pins(HashMap::new())
    }
}

impl PqPeerBook {
    /// Bound on remembered settled expectations, so discovery cannot grow the book without limit.
    pub const MAX_EXPECTATIONS: NonZeroUsize = NonZeroUsize::new(4_096).unwrap();

    /// A book that requires each pinned peer to authenticate its pinned `PqNodeId`.
    pub fn with_pins(pinned: HashMap<PeerId, B256>) -> Self {
        Self {
            pinned: Arc::new(Mutex::new(pinned)),
            pending: Default::default(),
            settled: Arc::new(Mutex::new(LruCache::new(Self::MAX_EXPECTATIONS))),
            leases: Default::default(),
            next_connection: Default::default(),
        }
    }

    /// Installs static/trusted `pins` that cannot be overwritten or evicted by discovery.
    pub fn pin_all(&self, pins: &HashMap<PeerId, B256>) {
        if pins.is_empty() {
            return;
        }
        let mut pinned = Self::lock(&self.pinned);
        let (mut pending, mut settled) = (Self::lock(&self.pending), Self::lock(&self.settled));
        for (&peer, &node_id) in pins {
            pinned.insert(peer, node_id);
            pending.remove(&peer);
            settled.pop(&peer);
        }
    }

    /// Promotes any remembered settled expectation for `peer` into `pending` when starting a dial.
    pub fn promote(&self, peer: PeerId) {
        if Self::lock(&self.pinned).contains_key(&peer) {
            return;
        }
        let (mut pending, mut settled) = (Self::lock(&self.pending), Self::lock(&self.settled));
        if !pending.contains_key(&peer)
            && let Some(expectation) = settled.pop(&peer)
        {
            pending.insert(peer, expectation);
        }
    }

    /// Updates an already-pending dial's expectation if `enr_seq` is newer.
    pub fn update_pending(&self, peer: PeerId, node_id: B256, enr_seq: u64) -> bool {
        if Self::lock(&self.pinned).contains_key(&peer) {
            return false;
        }
        let mut pending = Self::lock(&self.pending);
        let Some(current) = pending.get_mut(&peer) else {
            return false;
        };
        if current.enr_seq < enr_seq {
            *current = PqExpectation { node_id, enr_seq };
            return true;
        }
        current.enr_seq == enr_seq && current.node_id == node_id
    }

    /// Records that `peer`'s ENR with sequence number `enr_seq` advertised `node_id`, pending
    /// until [`Self::settle`]. Returns `false`, changing nothing, if `peer` is pinned, a newer ENR
    /// was already recorded, or an ENR with the same sequence number advertised a different
    /// `PqNodeId`.
    pub fn expect(&self, peer: PeerId, node_id: B256, enr_seq: u64) -> bool {
        if Self::lock(&self.pinned).contains_key(&peer) {
            return false;
        }
        let (mut pending, settled) = (Self::lock(&self.pending), Self::lock(&self.settled));
        let current = pending.get(&peer).or_else(|| settled.peek(&peer));
        let accepted = current.is_none_or(|current| {
            current.enr_seq < enr_seq || (current.enr_seq == enr_seq && current.node_id == node_id)
        });
        if accepted {
            pending.insert(peer, PqExpectation { node_id, enr_seq });
        }
        accepted
    }

    /// Moves `peer`'s pending expectation into the bounded history once its dial has settled.
    pub fn settle(&self, peer: &PeerId) {
        let (mut pending, mut settled) = (Self::lock(&self.pending), Self::lock(&self.settled));
        if let Some(expectation) = pending.remove(peer) {
            settled.put(*peer, expectation);
        }
    }

    /// The `PqNodeId` `peer` must authenticate, if it is pinned or its ENR advertised one.
    pub fn expected(&self, peer: &PeerId) -> Option<B256> {
        let (pending, settled) = (Self::lock(&self.pending), Self::lock(&self.settled));
        self.expectation(peer, &pending, &settled)
    }

    /// Admits a connection on which `peer` authenticated `identity`, if `identity` matches what
    /// `peer` is expected to authenticate at this moment. The returned lease keeps `identity`
    /// listed until it is dropped. On a mismatch, returns the expected `PqNodeId`.
    pub fn admit(&self, peer: PeerId, identity: PqPeer) -> Result<PqPeerLease, B256> {
        let (pending, settled) = (Self::lock(&self.pending), Self::lock(&self.settled));
        if let Some(expected) = self.expectation(&peer, &pending, &settled)
            && expected != identity.node_id
        {
            return Err(expected);
        }
        let connection = self.next_connection.fetch_add(1, Ordering::Relaxed);
        Self::lock(&self.leases).entry(peer).or_default().insert(connection, identity);
        Ok(PqPeerLease { leases: Arc::clone(&self.leases), peer, connection })
    }

    /// The identity `peer` authenticated on its most recent live connection, if any.
    pub fn authenticated(&self, peer: &PeerId) -> Option<PqPeer> {
        Self::lock(&self.leases)
            .get(peer)
            .and_then(|connections| connections.values().next_back())
            .copied()
    }

    /// Every peer with a live PQ-authenticated connection, with its most recent identity.
    pub fn authenticated_peers(&self) -> HashMap<PeerId, PqPeer> {
        Self::lock(&self.leases)
            .iter()
            .filter_map(|(peer, connections)| Some((*peer, *connections.values().next_back()?)))
            .collect()
    }

    fn expectation(
        &self,
        peer: &PeerId,
        pending: &HashMap<PeerId, PqExpectation>,
        settled: &LruCache<PeerId, PqExpectation>,
    ) -> Option<B256> {
        let pinned = Self::lock(&self.pinned).get(peer).copied();
        pinned.or_else(|| {
            pending.get(peer).or_else(|| settled.peek(peer)).map(|expectation| expectation.node_id)
        })
    }

    /// Locks one of the book's maps. Methods that lock several take `pending`, then `settled`,
    /// then `leases`, so they never deadlock.
    fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
        mutex.lock().expect("the pq peer book is never poisoned")
    }
}

impl Drop for PqPeerLease {
    fn drop(&mut self) {
        let mut leases = PqPeerBook::lock(&self.leases);
        if let Entry::Occupied(mut connections) = leases.entry(self.peer) {
            connections.get_mut().remove(&self.connection);
            if connections.get().is_empty() {
                connections.remove();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity(byte: u8) -> PqPeer {
        PqPeer { scheme: PqScheme::Falcon512, node_id: B256::repeat_byte(byte) }
    }

    #[test]
    fn a_newer_enr_replaces_the_expectation_and_an_older_one_does_not() {
        let book = PqPeerBook::default();
        let peer = PeerId::random();
        assert_eq!(book.expected(&peer), None);

        assert!(book.expect(peer, B256::repeat_byte(1), 5));
        assert!(!book.expect(peer, B256::repeat_byte(2), 4));
        assert_eq!(book.expected(&peer), Some(B256::repeat_byte(1)));
        assert!(book.expect(peer, B256::repeat_byte(3), 6));
        assert_eq!(book.expected(&peer), Some(B256::repeat_byte(3)));
    }

    #[test]
    fn an_equal_sequence_enr_cannot_change_the_expected_node_id() {
        let book = PqPeerBook::default();
        let peer = PeerId::random();
        assert!(book.expect(peer, B256::repeat_byte(1), 5));
        book.settle(&peer);
        assert!(!book.expect(peer, B256::repeat_byte(2), 5));
        assert!(book.expect(peer, B256::repeat_byte(1), 5));
        assert_eq!(book.expected(&peer), Some(B256::repeat_byte(1)));
    }

    #[test]
    fn pins_and_pending_dials_survive_a_flood_of_settled_expectations() {
        let pinned = PeerId::random();
        let book = PqPeerBook::with_pins(HashMap::from([(pinned, B256::repeat_byte(7))]));
        assert!(!book.expect(pinned, B256::repeat_byte(8), u64::MAX));
        let dialing = PeerId::random();
        assert!(book.expect(dialing, B256::repeat_byte(9), 1));

        for _ in 0..=PqPeerBook::MAX_EXPECTATIONS.get() {
            let peer = PeerId::random();
            book.expect(peer, B256::repeat_byte(1), 1);
            book.settle(&peer);
        }
        assert_eq!(book.expected(&pinned), Some(B256::repeat_byte(7)));
        assert_eq!(book.expected(&dialing), Some(B256::repeat_byte(9)));
    }

    #[test]
    fn admission_requires_the_expected_identity() {
        let book = PqPeerBook::default();
        let peer = PeerId::random();
        book.expect(peer, B256::repeat_byte(1), 1);
        assert_eq!(book.admit(peer, identity(2)).unwrap_err(), B256::repeat_byte(1));
        assert_eq!(book.authenticated(&peer), None);
        let _lease = book.admit(peer, identity(1)).unwrap();
        assert_eq!(book.authenticated(&peer), Some(identity(1)));
    }

    #[test]
    fn each_lease_releases_only_its_own_connection() {
        let book = PqPeerBook::default();
        let peer = PeerId::random();
        let first = book.admit(peer, identity(1)).unwrap();
        let second = book.admit(peer, identity(1)).unwrap();
        assert_eq!(book.authenticated_peers(), HashMap::from([(peer, identity(1))]));

        drop(second);
        assert_eq!(book.authenticated(&peer), Some(identity(1)));
        drop(first);
        assert_eq!(book.authenticated(&peer), None);
        assert!(book.authenticated_peers().is_empty());
    }
}
