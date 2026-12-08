//! The `/base/pq-transport/1` connection security upgrade.

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use alloy_primitives::B256;
use base_common_pq::{EpochSignerError, MlKem768, PqFrameCipher, PqPeerBundle, PqPeerIdentity};
use futures::{
    AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt,
    future::{BoxFuture, Either},
};
use libp2p::{
    PeerId,
    core::upgrade::{InboundConnectionUpgrade, OutboundConnectionUpgrade, UpgradeInfo},
    identity::Keypair,
    noise,
};
use sha2::{Digest, Sha256};

use crate::{PqPeer, PqPeerBook, PqStream};

/// How a node secures consensus connections with `/base/pq-transport/1`.
#[derive(Debug, Clone)]
pub struct PqTransportConfig {
    /// The node's post-quantum identity.
    pub identity: Arc<PqPeerIdentity>,
    /// Whether to refuse peers that do not complete `/base/pq-transport/1`. Otherwise peers that
    /// only offer `/noise` connect over plain Noise, unless their ENR advertised a `"pq"` entry.
    pub required: bool,
}

/// Why `/base/pq-transport/1` or its `/noise` fallback refused a connection.
#[derive(Debug, thiserror::Error)]
pub enum PqTransportError {
    /// The outer Noise handshake failed.
    #[error("noise handshake failed: {0}")]
    Noise(#[from] noise::Error),
    /// Reading or writing a handshake message failed.
    #[error("handshake I/O failed: {0}")]
    Io(#[from] std::io::Error),
    /// The handshake did not finish within [`PqSecurityUpgrade::HANDSHAKE_TIMEOUT`].
    #[error("handshake timed out")]
    Timeout,
    /// A handshake message has the wrong length or encoding.
    #[error("malformed {0} message")]
    Malformed(&'static str),
    /// The peer presented a different `PqNodeId` than its ENR advertised or its `Init` claimed.
    #[error("peer has PqNodeId {actual}, expected {expected}")]
    NodeIdMismatch {
        /// The `PqNodeId` its ENR advertised or its `Init` claimed.
        expected: B256,
        /// The `PqNodeId` it presented.
        actual: B256,
    },
    /// The peer's handshake signature does not verify.
    #[error("invalid handshake signature from {0}")]
    InvalidSignature(PeerId),
    /// The local identity could not sign the handshake.
    #[error("local handshake signing failed: {0}")]
    Signing(#[from] EpochSignerError),
    /// The peer negotiated plain `/noise` although its ENR advertised a post-quantum identity.
    #[error("peer {0} advertised a PQ identity but negotiated plain noise")]
    Downgrade(PeerId),
}

/// A side of the `/base/pq-transport/1` handshake.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PqRole {
    /// The dialer.
    Initiator,
    /// The listener.
    Responder,
}

/// The inputs of the handshake transcript hash `th` (`docs/pq/SPEC.md`, section 7.2).
#[derive(Debug, Clone, Copy)]
pub struct PqTranscript<'a> {
    /// The consensus chain id.
    pub chain_id: u64,
    /// The dialing peer.
    pub initiator: &'a PeerId,
    /// The listening peer.
    pub responder: &'a PeerId,
    /// The initiator's nonce.
    pub initiator_nonce: &'a B256,
    /// The responder's nonce.
    pub responder_nonce: &'a B256,
    /// The initiator's ephemeral ML-KEM-768 encapsulation key.
    pub encapsulation_key: &'a [u8],
    /// The responder's ML-KEM-768 ciphertext.
    pub ciphertext: &'a [u8],
    /// The initiator's `PqNodeId`.
    pub initiator_node_id: &'a B256,
    /// The responder's `PqNodeId`.
    pub responder_node_id: &'a B256,
}

impl PqTranscript<'_> {
    /// Domain prefix of [`Self::hash`].
    pub const DOMAIN: &'static [u8] = b"base:pq-transport:v1";
    /// Role suffix of the message the responder signs.
    pub const RESPONDER: &'static [u8] = b"responder";
    /// Role suffix of the message the initiator signs.
    pub const INITIATOR: &'static [u8] = b"initiator";

    /// `th = SHA256(DOMAIN || chain_id(8 BE) || len(initiator)(2 BE) || initiator ||
    /// len(responder)(2 BE) || responder || nonce_i || nonce_r || ek || ct || pq_node_id_i ||
    /// pq_node_id_r)`, with the peer ids in their multihash encoding.
    pub fn hash(&self) -> B256 {
        let mut hasher = Sha256::new();
        hasher.update(Self::DOMAIN);
        hasher.update(self.chain_id.to_be_bytes());
        for peer in [self.initiator, self.responder] {
            let bytes = peer.to_bytes();
            hasher.update((bytes.len() as u16).to_be_bytes());
            hasher.update(bytes);
        }
        hasher.update(self.initiator_nonce);
        hasher.update(self.responder_nonce);
        hasher.update(self.encapsulation_key);
        hasher.update(self.ciphertext);
        hasher.update(self.initiator_node_id);
        hasher.update(self.responder_node_id);
        B256::from_slice(&hasher.finalize())
    }

    /// `SHA256(th || role)`: the message one side signs, so neither side's signature can be
    /// replayed as the other's.
    pub fn role_message(transcript_hash: &B256, role: &[u8]) -> B256 {
        B256::from_slice(&Sha256::new().chain_update(transcript_hash).chain_update(role).finalize())
    }
}

/// The connection security upgrade of consensus p2p with a post-quantum identity
/// (`docs/pq/SPEC.md`, section 7.2).
///
/// Offers `/base/pq-transport/1` and, unless PQ is required, `/noise` as a fallback. Both start
/// with libp2p Noise (`Noise_XX_25519`), which authenticates the libp2p peer ids. On
/// `/base/pq-transport/1` a three-message handshake follows inside Noise:
///
/// 1. `Init`: `nonce_i(32) || mlkem768_ek(1184) || pq_node_id_i(32)`.
/// 2. `Resp`: `nonce_r(32) || mlkem768_ct(1088) || bundle_r`, where `bundle_r` signs
///    `SHA256(th || "responder")`.
/// 3. `Confirm`: `bundle_i`, signing `SHA256(th || "initiator")`.
///
/// Each message is `len(2 BE) || body`. Then both sides derive [`PqFrameCipher`]s from the ML-KEM
/// shared secret and `th`, and the connection continues as a [`PqStream`] inside Noise, so it stays
/// confidential while either X25519 or ML-KEM-768 holds. A peer whose ENR advertised a `PqNodeId`
/// ([`PqPeerBook::expected`]) must authenticate exactly that identity, on either protocol.
#[derive(derive_more::Debug, Clone)]
pub struct PqSecurityUpgrade {
    #[debug(skip)]
    noise: noise::Config,
    identity: Arc<PqPeerIdentity>,
    required: bool,
    chain_id: u64,
    local_peer_id: PeerId,
    peers: PqPeerBook,
}

impl PqSecurityUpgrade {
    /// The protocol name.
    pub const PROTOCOL: &'static str = "/base/pq-transport/1";
    /// The classical fallback protocol name.
    pub const NOISE_PROTOCOL: &'static str = "/noise";
    /// Bound on the whole upgrade, so a stalled peer cannot hold a pending connection.
    pub const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
    /// Length of the `Init` body.
    pub const INIT_LEN: usize = 32 + MlKem768::ENCAPSULATION_KEY_LEN + 32;
    /// Shortest `Resp` body: everything but the bundle, plus its tag.
    pub const MIN_RESP_LEN: usize = 32 + MlKem768::CIPHERTEXT_LEN + 1;
    /// Longest handshake message body: a `Resp` with the longest bundle.
    pub const MAX_MESSAGE_LEN: usize =
        32 + MlKem768::CIPHERTEXT_LEN + PqPeerIdentity::MAX_BUNDLE_LEN;

    /// Creates the upgrade for the node with libp2p `keypair`, authenticating handshakes for
    /// `chain_id` and recording peers in `peers`.
    pub fn new(
        keypair: &Keypair,
        config: PqTransportConfig,
        chain_id: u64,
        peers: PqPeerBook,
    ) -> Result<Self, noise::Error> {
        Ok(Self {
            noise: noise::Config::new(keypair)?,
            identity: config.identity,
            required: config.required,
            chain_id,
            local_peer_id: keypair.public().to_peer_id(),
            peers,
        })
    }

    /// Runs the dialer's side of the handshake over the established Noise stream `io` and returns
    /// the encrypted stream with the identity the listener authenticated.
    pub async fn initiate<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut io: S,
        remote: PeerId,
    ) -> Result<(PqStream<S>, PqPeer), PqTransportError> {
        let (decapsulation_key, encapsulation_key) = MlKem768::generate();
        let initiator_nonce = B256::random();
        let initiator_node_id = self.identity.node_id();
        let init = [initiator_nonce.as_slice(), &encapsulation_key, initiator_node_id.as_slice()];
        Self::write_message(&mut io, &init.concat()).await?;

        let resp = Self::read_message(&mut io, Self::MIN_RESP_LEN, "Resp").await?;
        let (responder_nonce, rest) = resp.split_at(32);
        let (ciphertext, bundle) = rest.split_at(MlKem768::CIPHERTEXT_LEN);
        let bundle = PqPeerBundle::decode(bundle).ok_or(PqTransportError::Malformed("Resp"))?;
        let responder = PqPeer { scheme: bundle.scheme(), node_id: bundle.node_id() };
        self.check_expected(&remote, &responder.node_id)?;
        let shared_secret =
            decapsulation_key.decapsulate(ciphertext).ok_or(PqTransportError::Malformed("Resp"))?;
        let transcript_hash = PqTranscript {
            chain_id: self.chain_id,
            initiator: &self.local_peer_id,
            responder: &remote,
            initiator_nonce: &initiator_nonce,
            responder_nonce: &B256::from_slice(responder_nonce),
            encapsulation_key: &encapsulation_key,
            ciphertext,
            initiator_node_id: &initiator_node_id,
            responder_node_id: &responder.node_id,
        }
        .hash();
        let responder_message =
            PqTranscript::role_message(&transcript_hash, PqTranscript::RESPONDER);
        if !bundle.verify(self.chain_id, Self::now(), &responder_message) {
            return Err(PqTransportError::InvalidSignature(remote));
        }

        let initiator_message =
            PqTranscript::role_message(&transcript_hash, PqTranscript::INITIATOR);
        Self::write_message(&mut io, &self.identity.sign_bundle(&initiator_message)?).await?;

        let (send, recv) = PqFrameCipher::derive_pair(&shared_secret, &transcript_hash);
        Ok((PqStream::new(io, send, recv), responder))
    }

    /// Runs the listener's side of the handshake over the established Noise stream `io` and
    /// returns the encrypted stream with the identity the dialer authenticated.
    pub async fn respond<S: AsyncRead + AsyncWrite + Unpin>(
        &self,
        mut io: S,
        remote: PeerId,
    ) -> Result<(PqStream<S>, PqPeer), PqTransportError> {
        let init = Self::read_message(&mut io, Self::INIT_LEN, "Init").await?;
        if init.len() != Self::INIT_LEN {
            return Err(PqTransportError::Malformed("Init"));
        }
        let (initiator_nonce, rest) = init.split_at(32);
        let (encapsulation_key, initiator_node_id) = rest.split_at(MlKem768::ENCAPSULATION_KEY_LEN);
        let initiator_node_id = B256::from_slice(initiator_node_id);
        self.check_expected(&remote, &initiator_node_id)?;
        let (ciphertext, shared_secret) =
            MlKem768::encapsulate(encapsulation_key).ok_or(PqTransportError::Malformed("Init"))?;
        let responder_nonce = B256::random();
        let responder_node_id = self.identity.node_id();
        let transcript_hash = PqTranscript {
            chain_id: self.chain_id,
            initiator: &remote,
            responder: &self.local_peer_id,
            initiator_nonce: &B256::from_slice(initiator_nonce),
            responder_nonce: &responder_nonce,
            encapsulation_key,
            ciphertext: &ciphertext,
            initiator_node_id: &initiator_node_id,
            responder_node_id: &responder_node_id,
        }
        .hash();
        let responder_message =
            PqTranscript::role_message(&transcript_hash, PqTranscript::RESPONDER);
        let bundle = self.identity.sign_bundle(&responder_message)?;
        Self::write_message(&mut io, &[responder_nonce.as_slice(), &ciphertext, &bundle].concat())
            .await?;

        let confirm = Self::read_message(&mut io, 1, "Confirm").await?;
        let bundle =
            PqPeerBundle::decode(&confirm).ok_or(PqTransportError::Malformed("Confirm"))?;
        let initiator = PqPeer { scheme: bundle.scheme(), node_id: bundle.node_id() };
        if initiator.node_id != initiator_node_id {
            return Err(PqTransportError::NodeIdMismatch {
                expected: initiator_node_id,
                actual: initiator.node_id,
            });
        }
        let initiator_message =
            PqTranscript::role_message(&transcript_hash, PqTranscript::INITIATOR);
        if !bundle.verify(self.chain_id, Self::now(), &initiator_message) {
            return Err(PqTransportError::InvalidSignature(remote));
        }

        let (recv, send) = PqFrameCipher::derive_pair(&shared_secret, &transcript_hash);
        Ok((PqStream::new(io, send, recv), initiator))
    }

    fn check_expected(&self, remote: &PeerId, actual: &B256) -> Result<(), PqTransportError> {
        match self.peers.expected(remote) {
            Some(expected) if expected != *actual => {
                Err(PqTransportError::NodeIdMismatch { expected, actual: *actual })
            }
            _ => Ok(()),
        }
    }

    async fn write_message<S: AsyncWrite + Unpin>(io: &mut S, body: &[u8]) -> std::io::Result<()> {
        let len = u16::try_from(body.len()).expect("handshake messages are below 64 KiB");
        io.write_all(&len.to_be_bytes()).await?;
        io.write_all(body).await?;
        io.flush().await
    }

    /// Reads one message of `min_len..=`[`Self::MAX_MESSAGE_LEN`] bytes, rejecting any other
    /// length before reading its body.
    async fn read_message<S: AsyncRead + Unpin>(
        io: &mut S,
        min_len: usize,
        name: &'static str,
    ) -> Result<Vec<u8>, PqTransportError> {
        let mut len = [0; 2];
        io.read_exact(&mut len).await?;
        let len = u16::from_be_bytes(len) as usize;
        if !(min_len..=Self::MAX_MESSAGE_LEN).contains(&len) {
            return Err(PqTransportError::Malformed(name));
        }
        let mut body = vec![0; len];
        io.read_exact(&mut body).await?;
        Ok(body)
    }

    fn now() -> u64 {
        SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |elapsed| elapsed.as_secs())
    }

    /// Finishes a connection whose Noise handshake authenticated `remote`, on the negotiated
    /// `protocol`.
    async fn secure<S: AsyncRead + AsyncWrite + Unpin>(
        self,
        remote: PeerId,
        io: S,
        protocol: &'static str,
        role: PqRole,
    ) -> Result<(PeerId, Either<PqStream<S>, S>), PqTransportError> {
        if protocol == Self::NOISE_PROTOCOL {
            if self.peers.expected(&remote).is_some() {
                return Err(PqTransportError::Downgrade(remote));
            }
            return Ok((remote, Either::Right(io)));
        }
        let (stream, identity) = match role {
            PqRole::Initiator => self.initiate(io, remote).await?,
            PqRole::Responder => self.respond(io, remote).await?,
        };
        self.peers.authenticate(remote, identity);
        debug!(target: "gossip", peer_id = %remote, node_id = %identity.node_id, scheme = ?identity.scheme, "Authenticated PQ peer");
        Ok((remote, Either::Left(stream)))
    }
}

/// The stream a [`PqSecurityUpgrade`] produces over a connection `C`.
pub type PqSecureStream<C> = Either<PqStream<noise::Output<C>>, noise::Output<C>>;

impl UpgradeInfo for PqSecurityUpgrade {
    type Info = &'static str;
    type InfoIter = Vec<Self::Info>;

    fn protocol_info(&self) -> Self::InfoIter {
        if self.required {
            vec![Self::PROTOCOL]
        } else {
            vec![Self::PROTOCOL, Self::NOISE_PROTOCOL]
        }
    }
}

impl<C> InboundConnectionUpgrade<C> for PqSecurityUpgrade
where
    C: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Output = (PeerId, PqSecureStream<C>);
    type Error = PqTransportError;
    type Future = BoxFuture<'static, Result<Self::Output, Self::Error>>;

    fn upgrade_inbound(self, socket: C, protocol: Self::Info) -> Self::Future {
        Box::pin(async move {
            tokio::time::timeout(Self::HANDSHAKE_TIMEOUT, async move {
                let (remote, io) =
                    self.noise.clone().upgrade_inbound(socket, Self::NOISE_PROTOCOL).await?;
                self.secure(remote, io, protocol, PqRole::Responder).await
            })
            .await
            .map_err(|_| PqTransportError::Timeout)?
        })
    }
}

impl<C> OutboundConnectionUpgrade<C> for PqSecurityUpgrade
where
    C: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    type Output = (PeerId, PqSecureStream<C>);
    type Error = PqTransportError;
    type Future = BoxFuture<'static, Result<Self::Output, Self::Error>>;

    fn upgrade_outbound(self, socket: C, protocol: Self::Info) -> Self::Future {
        Box::pin(async move {
            tokio::time::timeout(Self::HANDSHAKE_TIMEOUT, async move {
                let (remote, io) =
                    self.noise.clone().upgrade_outbound(socket, Self::NOISE_PROTOCOL).await?;
                self.secure(remote, io, protocol, PqRole::Initiator).await
            })
            .await
            .map_err(|_| PqTransportError::Timeout)?
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use base_common_pq::PqScheme;
    use libp2p::tcp::tokio::TcpStream;
    use tokio::{
        io::{AsyncReadExt as _, AsyncWriteExt as _},
        net::TcpListener,
    };

    use super::*;

    const CHAIN_ID: u64 = 8453;

    fn falcon_upgrade(seed: u8, chain_id: u64) -> PqSecurityUpgrade {
        let identity =
            PqPeerIdentity::from_seed(PqScheme::Falcon512, [seed; 32], chain_id).unwrap();
        PqSecurityUpgrade::new(
            &Keypair::generate_secp256k1(),
            PqTransportConfig { identity: Arc::new(identity), required: true },
            chain_id,
            PqPeerBook::default(),
        )
        .unwrap()
    }

    async fn tcp_pair() -> (tokio::net::TcpStream, tokio::net::TcpStream) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (dialed, accepted) =
            tokio::join!(tokio::net::TcpStream::connect(address), listener.accept());
        (dialed.unwrap(), accepted.unwrap().0)
    }

    /// Connects an initiator and a responder through a relay that flips the byte at
    /// `flip_at` of the responder-to-initiator stream, if set.
    async fn relayed_pair(flip_at: Option<usize>) -> (TcpStream, TcpStream) {
        let (initiator, mut initiator_relay) = tcp_pair().await;
        let (mut responder_relay, responder) = tcp_pair().await;
        tokio::spawn(async move {
            let (mut from_initiator, mut to_initiator) = initiator_relay.split();
            let (mut from_responder, mut to_responder) = responder_relay.split();
            // Each side's close must reach the other, or a peer that failed would leave the other
            // waiting for its next message.
            let forward = async {
                let copied = tokio::io::copy(&mut from_initiator, &mut to_responder).await;
                let _ = to_responder.shutdown().await;
                copied
            };
            let backward = async {
                let mut offset = 0;
                let mut chunk = [0; 4_096];
                loop {
                    let read = from_responder.read(&mut chunk).await?;
                    if read == 0 {
                        let _ = to_initiator.shutdown().await;
                        return io::Result::Ok(());
                    }
                    if let Some(index) = flip_at.and_then(|at| at.checked_sub(offset))
                        && index < read
                    {
                        chunk[index] ^= 1;
                    }
                    offset += read;
                    to_initiator.write_all(&chunk[..read]).await?;
                }
            };
            let _ = tokio::join!(forward, backward);
        });
        (TcpStream(initiator), TcpStream(responder))
    }

    /// Length of the responder's `Resp` message for a Falcon-512 identity, prefix included.
    const FALCON_RESP_LEN: usize =
        2 + 32 + MlKem768::CIPHERTEXT_LEN + PqPeerIdentity::DIRECT_BUNDLE_LEN;

    #[tokio::test]
    async fn the_handshake_authenticates_both_sides_and_encrypts_both_directions() {
        let (initiator, responder) = (falcon_upgrade(1, CHAIN_ID), falcon_upgrade(2, CHAIN_ID));
        let (initiator_io, responder_io) = relayed_pair(None).await;
        let (initiated, responded) = tokio::join!(
            initiator.initiate(initiator_io, responder.local_peer_id),
            responder.respond(responder_io, initiator.local_peer_id),
        );
        let (mut initiator_stream, authenticated_responder) = initiated.unwrap();
        let (mut responder_stream, authenticated_initiator) = responded.unwrap();
        assert_eq!(authenticated_responder.node_id, responder.identity.node_id());
        assert_eq!(authenticated_initiator.node_id, initiator.identity.node_id());
        assert_eq!(authenticated_initiator.scheme, PqScheme::Falcon512);

        initiator_stream.write_all(b"ping").await.unwrap();
        initiator_stream.flush().await.unwrap();
        let mut received = [0; 4];
        responder_stream.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"ping");
        responder_stream.write_all(b"pong").await.unwrap();
        responder_stream.flush().await.unwrap();
        initiator_stream.read_exact(&mut received).await.unwrap();
        assert_eq!(&received, b"pong");
    }

    #[tokio::test]
    async fn a_different_chain_id_fails_the_handshake() {
        let (initiator, responder) = (falcon_upgrade(1, CHAIN_ID + 1), falcon_upgrade(2, CHAIN_ID));
        let (initiator_io, responder_io) = relayed_pair(None).await;
        let (initiated, _) = tokio::join!(
            initiator.initiate(initiator_io, responder.local_peer_id),
            responder.respond(responder_io, initiator.local_peer_id),
        );
        assert!(matches!(initiated, Err(PqTransportError::InvalidSignature(_))));
    }

    #[tokio::test]
    async fn a_tampered_handshake_signature_fails_the_handshake() {
        let (initiator, responder) = (falcon_upgrade(1, CHAIN_ID), falcon_upgrade(2, CHAIN_ID));
        let (initiator_io, responder_io) = relayed_pair(Some(FALCON_RESP_LEN - 1)).await;
        let (initiated, _) = tokio::join!(
            initiator.initiate(initiator_io, responder.local_peer_id),
            responder.respond(responder_io, initiator.local_peer_id),
        );
        assert!(matches!(initiated, Err(PqTransportError::InvalidSignature(_))));
    }

    #[tokio::test]
    async fn a_tampered_record_fails_closed() {
        let (initiator, responder) = (falcon_upgrade(1, CHAIN_ID), falcon_upgrade(2, CHAIN_ID));
        let (initiator_io, responder_io) =
            relayed_pair(Some(FALCON_RESP_LEN + PqStream::<()>::HEADER_LEN)).await;
        let (initiated, responded) = tokio::join!(
            initiator.initiate(initiator_io, responder.local_peer_id),
            responder.respond(responder_io, initiator.local_peer_id),
        );
        let (mut initiator_stream, _) = initiated.unwrap();
        let (mut responder_stream, _) = responded.unwrap();
        responder_stream.write_all(b"block").await.unwrap();
        responder_stream.flush().await.unwrap();
        let error = initiator_stream.read_exact(&mut [0; 5]).await.unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn a_peer_must_authenticate_the_node_id_its_enr_advertised() {
        let (initiator, responder) = (falcon_upgrade(1, CHAIN_ID), falcon_upgrade(2, CHAIN_ID));
        initiator.peers.expect(responder.local_peer_id, B256::repeat_byte(0xee), 1);
        let (initiator_io, responder_io) = relayed_pair(None).await;
        let (initiated, _) = tokio::join!(
            initiator.initiate(initiator_io, responder.local_peer_id),
            responder.respond(responder_io, initiator.local_peer_id),
        );
        assert!(matches!(
            initiated,
            Err(PqTransportError::NodeIdMismatch { expected, actual })
                if expected == B256::repeat_byte(0xee) && actual == responder.identity.node_id()
        ));
    }

    #[tokio::test]
    async fn oversized_handshake_messages_are_rejected_before_their_body() {
        let responder = falcon_upgrade(2, CHAIN_ID);
        let (mut initiator_io, responder_io) = tcp_pair().await;
        let oversized = u16::try_from(PqSecurityUpgrade::MAX_MESSAGE_LEN + 1).unwrap();
        initiator_io.write_all(&oversized.to_be_bytes()).await.unwrap();
        let responded = responder.respond(TcpStream(responder_io), PeerId::random()).await;
        assert!(matches!(responded, Err(PqTransportError::Malformed("Init"))));
    }

    #[test]
    fn the_transcript_binds_every_input() {
        let (initiator, responder) = (PeerId::random(), PeerId::random());
        let (nonce, key, node) = (B256::repeat_byte(1), [2; 4], B256::repeat_byte(3));
        let transcript = PqTranscript {
            chain_id: CHAIN_ID,
            initiator: &initiator,
            responder: &responder,
            initiator_nonce: &nonce,
            responder_nonce: &nonce,
            encapsulation_key: &key,
            ciphertext: &key,
            initiator_node_id: &node,
            responder_node_id: &node,
        };
        let hash = transcript.hash();
        assert_ne!(hash, PqTranscript { chain_id: CHAIN_ID + 1, ..transcript }.hash());
        assert_ne!(
            hash,
            PqTranscript { initiator: &responder, responder: &initiator, ..transcript }.hash()
        );
        assert_ne!(
            PqTranscript::role_message(&hash, PqTranscript::RESPONDER),
            PqTranscript::role_message(&hash, PqTranscript::INITIATOR)
        );
    }
}
