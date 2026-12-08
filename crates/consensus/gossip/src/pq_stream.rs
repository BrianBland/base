//! The encrypted record layer of `/base/pq-transport/1`.

use std::{
    fmt, io,
    pin::Pin,
    task::{Context, Poll, ready},
};

use base_common_pq::PqFrameCipher;
use futures::{AsyncRead, AsyncWrite};

/// A stream wrapped in `/base/pq-transport/1` records (`docs/pq/SPEC.md`, section 7.2):
/// `plaintext_len(2 BE) || ciphertext || tag(16)`, where `plaintext_len` is
/// `1..=`[`Self::MAX_PLAINTEXT_LEN`] and is authenticated as associated data.
///
/// Each direction numbers its records from zero in the nonce, so any dropped, replayed, reordered,
/// or tampered record fails with [`io::ErrorKind::InvalidData`] and the stream is unusable from
/// then on. End of input inside a record fails with [`io::ErrorKind::UnexpectedEof`].
pub struct PqStream<S> {
    io: S,
    send: PqFrameCipher,
    recv: PqFrameCipher,
    /// The record being received: header, then ciphertext and tag, decrypted in place.
    read_buf: Box<[u8]>,
    read_filled: usize,
    /// The decrypted plaintext of the last record still to hand out, as `read_buf` indices.
    plaintext: std::ops::Range<usize>,
    /// The sealed record still to write, from `write_offset`.
    write_buf: Vec<u8>,
    write_offset: usize,
    seal_scratch: Vec<u8>,
}

impl<S> PqStream<S> {
    /// Largest plaintext of one record.
    pub const MAX_PLAINTEXT_LEN: usize = 16_384;
    /// Length of the plaintext length header.
    pub const HEADER_LEN: usize = 2;
    const MAX_RECORD_LEN: usize =
        Self::HEADER_LEN + Self::MAX_PLAINTEXT_LEN + PqFrameCipher::TAG_LEN;

    /// Wraps `io`, sealing writes with `send` and opening reads with `recv`.
    pub fn new(io: S, send: PqFrameCipher, recv: PqFrameCipher) -> Self {
        Self {
            io,
            send,
            recv,
            read_buf: vec![0; Self::MAX_RECORD_LEN].into_boxed_slice(),
            read_filled: 0,
            plaintext: 0..0,
            write_buf: Vec::with_capacity(Self::MAX_RECORD_LEN),
            write_offset: 0,
            seal_scratch: Vec::with_capacity(Self::MAX_PLAINTEXT_LEN + PqFrameCipher::TAG_LEN),
        }
    }

    fn invalid_data(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> io::Error {
        io::Error::new(io::ErrorKind::InvalidData, error)
    }

    /// The full length of the record being received, once its header has arrived.
    fn record_len(&self) -> io::Result<Option<usize>> {
        if self.read_filled < Self::HEADER_LEN {
            return Ok(None);
        }
        let plaintext_len = u16::from_be_bytes([self.read_buf[0], self.read_buf[1]]) as usize;
        if !(1..=Self::MAX_PLAINTEXT_LEN).contains(&plaintext_len) {
            return Err(Self::invalid_data(format!("record length {plaintext_len} out of range")));
        }
        Ok(Some(Self::HEADER_LEN + plaintext_len + PqFrameCipher::TAG_LEN))
    }
}

impl<S: AsyncWrite + Unpin> PqStream<S> {
    /// Writes out the sealed record that is still buffered.
    fn poll_drain(&mut self, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        while self.write_offset < self.write_buf.len() {
            let written = ready!(
                Pin::new(&mut self.io).poll_write(cx, &self.write_buf[self.write_offset..])
            )?;
            if written == 0 {
                return Poll::Ready(Err(io::ErrorKind::WriteZero.into()));
            }
            self.write_offset += written;
        }
        Poll::Ready(Ok(()))
    }
}

impl<S: AsyncRead + Unpin> AsyncRead for PqStream<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut [u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        loop {
            if !this.plaintext.is_empty() {
                let len = buf.len().min(this.plaintext.len());
                let start = this.plaintext.start;
                buf[..len].copy_from_slice(&this.read_buf[start..start + len]);
                this.plaintext.start += len;
                return Poll::Ready(Ok(len));
            }
            let wanted = this.record_len()?.unwrap_or(Self::HEADER_LEN);
            if this.read_filled == wanted && wanted > Self::HEADER_LEN {
                let (header, sealed) = this.read_buf[..wanted].split_at_mut(Self::HEADER_LEN);
                let plaintext_len =
                    this.recv.open(header, sealed).map_err(Self::invalid_data)?.len();
                this.plaintext = Self::HEADER_LEN..Self::HEADER_LEN + plaintext_len;
                this.read_filled = 0;
                continue;
            }
            let read = ready!(
                Pin::new(&mut this.io).poll_read(cx, &mut this.read_buf[this.read_filled..wanted])
            )?;
            if read == 0 {
                return Poll::Ready(if this.read_filled == 0 {
                    Ok(0)
                } else {
                    Err(io::ErrorKind::UnexpectedEof.into())
                });
            }
            this.read_filled += read;
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for PqStream<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        ready!(this.poll_drain(cx))?;
        if buf.is_empty() {
            return Poll::Ready(Ok(0));
        }
        let len = buf.len().min(Self::MAX_PLAINTEXT_LEN);
        let header = (len as u16).to_be_bytes();
        this.seal_scratch.clear();
        this.seal_scratch.extend_from_slice(&buf[..len]);
        this.send.seal(&header, &mut this.seal_scratch).map_err(io::Error::other)?;
        this.write_buf.clear();
        this.write_buf.extend_from_slice(&header);
        this.write_buf.extend_from_slice(&this.seal_scratch);
        this.write_offset = 0;
        Poll::Ready(Ok(len))
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_drain(cx))?;
        Pin::new(&mut this.io).poll_flush(cx)
    }

    fn poll_close(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        ready!(this.poll_drain(cx))?;
        Pin::new(&mut this.io).poll_close(cx)
    }
}

impl<S> fmt::Debug for PqStream<S> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("PqStream").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use alloy_primitives::B256;
    use futures::{AsyncReadExt, AsyncWriteExt, io::Cursor};

    use super::*;

    fn ciphers() -> (PqFrameCipher, PqFrameCipher) {
        PqFrameCipher::derive_pair(&[1; 32], &B256::repeat_byte(2))
    }

    /// Writes `payload` through a sending stream and returns the raw records.
    async fn seal(payload: &[u8]) -> Vec<u8> {
        let (send, recv) = ciphers();
        let mut stream = PqStream::new(Cursor::new(Vec::new()), send, recv);
        stream.write_all(payload).await.unwrap();
        stream.flush().await.unwrap();
        stream.io.into_inner()
    }

    async fn open(records: Vec<u8>) -> io::Result<Vec<u8>> {
        let (recv, send) = ciphers();
        let mut stream = PqStream::new(Cursor::new(records), send, recv);
        let mut plaintext = Vec::new();
        stream.read_to_end(&mut plaintext).await.map(|_| plaintext)
    }

    #[tokio::test]
    async fn payloads_split_into_bounded_records_and_round_trip() {
        let payload: Vec<u8> = (0..40_000u32).map(|i| i as u8).collect();
        let records = seal(&payload).await;
        let record_count = payload.len().div_ceil(PqStream::<()>::MAX_PLAINTEXT_LEN);
        assert_eq!(
            records.len(),
            payload.len() + record_count * (PqStream::<()>::HEADER_LEN + PqFrameCipher::TAG_LEN)
        );
        assert_eq!(open(records).await.unwrap(), payload);
    }

    #[tokio::test]
    async fn tampered_ciphertext_fails_closed() {
        let mut records = seal(b"gossip frame").await;
        records[PqStream::<()>::HEADER_LEN + 3] ^= 1;
        assert_eq!(open(records).await.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn tampered_or_out_of_range_lengths_fail_closed() {
        let mut shortened = seal(b"gossip frame").await;
        shortened[1] -= 1;
        assert!(open(shortened).await.is_err());
        let mut empty = seal(b"gossip frame").await;
        empty[..2].copy_from_slice(&[0, 0]);
        assert_eq!(open(empty).await.unwrap_err().kind(), io::ErrorKind::InvalidData);
        let mut oversized = seal(b"gossip frame").await;
        oversized[..2].copy_from_slice(&(16_385u16).to_be_bytes());
        assert_eq!(open(oversized).await.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn truncated_records_fail_and_replayed_records_fail() {
        let records = seal(b"gossip frame").await;
        let truncated = records[..records.len() - 1].to_vec();
        assert_eq!(open(truncated).await.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        let replayed = [records.clone(), records].concat();
        assert_eq!(open(replayed).await.unwrap_err().kind(), io::ErrorKind::InvalidData);
    }
}
