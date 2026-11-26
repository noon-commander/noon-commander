//! What goes over the pipes of an SFTP session, so that a server that keeps requests waiting
//! without a word can be told from one that is slow (ADR 0099).

use std::io::{self, IoSlice};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll, ready};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

/// The packets that went each way, and since when the server has said nothing. SFTP answers
/// each request with exactly one packet, so the requests that wait are those sent less those
/// answered.
#[derive(Debug)]
pub(crate) struct Traffic {
    sent: AtomicU64,
    answered: AtomicU64,
    /// When the server last sent a byte, or a request went out while none waited.
    heard: Mutex<Instant>,
}

impl Traffic {
    pub(crate) fn new() -> Arc<Self> {
        Arc::new(Self {
            sent: AtomicU64::new(0),
            answered: AtomicU64::new(0),
            heard: Mutex::new(Instant::now()),
        })
    }

    /// Since when the requests that wait have had no byte from the server; `None` if none
    /// waits. The same instant for as long as the server says nothing.
    pub(crate) fn silent_since(&self) -> Option<Instant> {
        let (waiting, heard) = self.heard();
        waiting.then_some(heard)
    }

    /// How long the session has been idle since the last answer; `None` while a request waits.
    pub(crate) fn idle(&self) -> Option<Duration> {
        let (waiting, heard) = self.heard();
        (!waiting).then(|| heard.elapsed())
    }

    /// Whether requests wait, and when the server last sent a byte or a request went out while
    /// none waited.
    fn heard(&self) -> (bool, Instant) {
        let heard = *self.heard.lock().unwrap_or_else(PoisonError::into_inner);
        let waiting = self.sent.load(Ordering::SeqCst) > self.answered.load(Ordering::SeqCst);
        (waiting, heard)
    }

    fn sent(&self, packets: u64) {
        if packets == 0 {
            return;
        }
        // The first request after a quiet spell waits from now, not from the last answer.
        if self.sent.load(Ordering::SeqCst) == self.answered.load(Ordering::SeqCst) {
            self.hear();
        }
        self.sent.fetch_add(packets, Ordering::SeqCst);
    }

    fn received(&self, packets: u64) {
        self.hear();
        self.answered.fetch_add(packets, Ordering::SeqCst);
    }

    fn hear(&self) {
        *self.heard.lock().unwrap_or_else(PoisonError::into_inner) = Instant::now();
    }
}

/// Counts the packets in a stream of SFTP packets: each is its length in 4 bytes, big-endian,
/// then that many bytes.
#[derive(Debug, Default)]
struct Packets {
    /// The bytes of the length read so far, while no packet is under way.
    length: [u8; 4],
    have: usize,
    /// Bytes of the packet under way still to come.
    left: usize,
}

impl Packets {
    /// Takes the next `bytes` of the stream; how many packets they end.
    fn feed(&mut self, mut bytes: &[u8]) -> u64 {
        let mut ended = 0;
        while !bytes.is_empty() {
            if self.left == 0 {
                let take = (self.length.len() - self.have).min(bytes.len());
                self.length[self.have..self.have + take].copy_from_slice(&bytes[..take]);
                self.have += take;
                bytes = &bytes[take..];
                if self.have < self.length.len() {
                    break;
                }
                self.have = 0;
                self.left = usize::try_from(u32::from_be_bytes(self.length)).unwrap_or(usize::MAX);
                if self.left == 0 {
                    ended += 1;
                }
            } else {
                let take = self.left.min(bytes.len());
                self.left -= take;
                bytes = &bytes[take..];
                if self.left == 0 {
                    ended += 1;
                }
            }
        }
        ended
    }
}

/// A pipe of an SFTP session that counts the packets that go through it into its [`Traffic`]:
/// requests as it writes them, answers as it reads them.
#[derive(Debug)]
pub(crate) struct Counted<T> {
    inner: T,
    packets: Packets,
    traffic: Arc<Traffic>,
}

impl<T> Counted<T> {
    pub(crate) fn new(inner: T, traffic: Arc<Traffic>) -> Self {
        Self {
            inner,
            packets: Packets::default(),
            traffic,
        }
    }
}

impl<W: AsyncWrite + Unpin> AsyncWrite for Counted<W> {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let written = ready!(Pin::new(&mut this.inner).poll_write(context, buf))?;
        this.traffic.sent(this.packets.feed(&buf[..written]));
        Poll::Ready(Ok(written))
    }

    fn poll_write_vectored(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        bufs: &[IoSlice<'_>],
    ) -> Poll<io::Result<usize>> {
        let this = &mut *self;
        let written = ready!(Pin::new(&mut this.inner).poll_write_vectored(context, bufs))?;
        let mut left = written;
        let mut packets = 0;
        for buf in bufs {
            let take = left.min(buf.len());
            packets += this.packets.feed(&buf[..take]);
            left -= take;
        }
        this.traffic.sent(packets);
        Poll::Ready(Ok(written))
    }

    fn is_write_vectored(&self) -> bool {
        self.inner.is_write_vectored()
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.inner).poll_shutdown(context)
    }
}

impl<R: AsyncRead + Unpin> AsyncRead for Counted<R> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = &mut *self;
        let before = buf.filled().len();
        ready!(Pin::new(&mut this.inner).poll_read(context, buf))?;
        let read = &buf.filled()[before..];
        if !read.is_empty() {
            this.traffic.received(this.packets.feed(read));
        }
        Poll::Ready(Ok(()))
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    use super::*;

    fn packet(body: &[u8]) -> Vec<u8> {
        let mut packet = u32::try_from(body.len()).unwrap().to_be_bytes().to_vec();
        packet.extend_from_slice(body);
        packet
    }

    #[test]
    fn counts_packets_however_the_stream_is_cut() {
        let stream = [packet(b"init"), packet(b""), packet(&[7; 300])].concat();
        for cut in 1..stream.len() {
            let mut packets = Packets::default();
            let ended: u64 = stream.chunks(cut).map(|part| packets.feed(part)).sum();
            assert_eq!(ended, 3, "in parts of {cut}");
            assert_eq!((packets.have, packets.left), (0, 0), "in parts of {cut}");
        }
        let mut packets = Packets::default();
        assert_eq!(packets.feed(&stream[..6]), 0, "a packet half read");
        assert_eq!(packets.feed(&stream[6..]), 3);
    }

    #[tokio::test]
    async fn requests_wait_until_their_answers_come() {
        let traffic = Traffic::new();
        let (client, server) = tokio::io::duplex(1024);
        let (from_server, to_server) = tokio::io::split(client);
        let (mut server_reads, mut server_writes) = tokio::io::split(server);
        let mut requests = Counted::new(to_server, Arc::clone(&traffic));
        let mut answers = Counted::new(from_server, Arc::clone(&traffic));
        assert_eq!(traffic.silent_since(), None, "nothing asked");

        let two = [packet(b"stat"), packet(b"open")].concat();
        requests.write_all(&two).await.unwrap();
        let mut asked = vec![0; two.len()];
        server_reads.read_exact(&mut asked).await.unwrap();
        tokio::time::sleep(Duration::from_millis(30)).await;
        let since = traffic.silent_since().unwrap();
        assert!(since.elapsed() >= Duration::from_millis(30));
        assert_eq!(traffic.silent_since(), Some(since), "the same silence");
        assert_eq!(traffic.idle(), None, "requests wait");

        // One answer: the other request waits, from that answer on.
        let answer = packet(b"attrs");
        server_writes.write_all(&answer).await.unwrap();
        let mut read = vec![0; answer.len()];
        answers.read_exact(&mut read).await.unwrap();
        assert!(
            traffic.silent_since().unwrap() > since,
            "a silence of its own"
        );
        server_writes.write_all(&packet(b"handle")).await.unwrap();
        let mut read = vec![0; 10];
        answers.read_exact(&mut read).await.unwrap();
        assert_eq!(traffic.silent_since(), None, "all answered");
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(traffic.idle().unwrap() >= Duration::from_millis(30));
    }
}
