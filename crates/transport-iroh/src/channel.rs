use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use iroh::endpoint::{RecvStream, SendStream, VarInt};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::{Mutex, watch};

use crate::{CLOSE_WAIT, Error, IrohPipe, Role, Route};

pub const MAX_MESSAGE: usize = 64 * 1024;

const HEADER: usize = 4;
const DONE: u32 = 0;
const OPENING: u8 = 1;

pub struct Channel {
    pipe: IrohPipe,
    send: Mutex<SendStream>,
    received: Mutex<(RecvStream, Vec<u8>)>,
}

impl IrohPipe {
    pub async fn into_channel(self) -> Result<Channel, Error> {
        let stream = |e: &dyn std::fmt::Display| Error::Stream(e.to_string());
        let opened = match self.role {
            Role::Sender => match self.connection.open_bi().await {
                Ok((mut send, recv)) => send
                    .write_all(&[OPENING])
                    .await
                    .map(|()| (send, recv))
                    .map_err(|e| stream(&e)),
                Err(e) => Err(stream(&e)),
            },
            Role::Receiver => match self.connection.accept_bi().await {
                Ok((send, mut recv)) => recv
                    .read_exact(&mut [0u8])
                    .await
                    .map(|()| (send, recv))
                    .map_err(|e| stream(&e)),
                Err(e) => Err(stream(&e)),
            },
        };
        let (send, recv) = match opened {
            Ok(streams) => streams,
            Err(e) => {
                self.abort().await;
                return Err(e);
            }
        };
        Ok(Channel {
            pipe: self,
            send: Mutex::new(send),
            received: Mutex::new((recv, Vec::new())),
        })
    }
}

impl Channel {
    #[must_use]
    pub fn describe(&self) -> &str {
        self.pipe.describe()
    }

    #[must_use]
    pub fn route(&self) -> watch::Receiver<Option<Route>> {
        self.pipe.route()
    }

    pub async fn send(&self, message: &[u8]) -> Result<(), Error> {
        if message.len() > MAX_MESSAGE {
            return Err(Error::Stream(format!(
                "a message of {} bytes is over the {MAX_MESSAGE}-byte limit",
                message.len()
            )));
        }
        let len = u32::try_from(message.len()).expect("the limit fits a u32");
        let mut frame = Vec::with_capacity(HEADER + message.len());
        frame.extend_from_slice(&len.to_be_bytes());
        frame.extend_from_slice(message);
        self.send
            .lock()
            .await
            .write_all(&frame)
            .await
            .map_err(|e| Error::Stream(e.to_string()))
    }

    pub async fn receive(&self) -> Result<Option<Vec<u8>>, Error> {
        let mut guard = self.received.lock().await;
        let (recv, received) = &mut *guard;
        let mut chunk = [0u8; 4096];
        loop {
            if let Some(message) = take_frame(received)? {
                return Ok(Some(message));
            }
            match recv.read(&mut chunk).await {
                Ok(Some(n)) => received.extend_from_slice(&chunk[..n]),
                Ok(None) => return ended(received),
                Err(e) => return Err(Error::Stream(e.to_string())),
            }
        }
    }

    /// The largest datagram the connection's path takes now (None: the peer takes none). It can change as the
    /// path does (a relay, then a direct path).
    #[must_use]
    pub fn max_datagram_size(&self) -> Option<usize> {
        self.pipe.connection.max_datagram_size()
    }

    /// One unreliable datagram beside the messages: it may be lost, duplicated or arrive out of order, and never
    /// waits behind a lost one. Refused when it is over `max_datagram_size`.
    pub fn send_datagram(&self, datagram: &[u8]) -> Result<(), Error> {
        self.pipe
            .connection
            .send_datagram(datagram.to_vec().into())
            .map_err(|e| Error::Stream(e.to_string()))
    }

    /// The next datagram the other side sent; None once either side closed the connection.
    pub async fn receive_datagram(&self) -> Result<Option<Vec<u8>>, Error> {
        match self.pipe.connection.read_datagram().await {
            Ok(datagram) => Ok(Some(datagram.to_vec())),
            Err(iroh::endpoint::ConnectionError::ApplicationClosed(closed))
                if closed.error_code == VarInt::from_u32(DONE) =>
            {
                Ok(None)
            }
            Err(iroh::endpoint::ConnectionError::LocallyClosed) => Ok(None),
            Err(e) => Err(Error::Stream(e.to_string())),
        }
    }

    /// A new byte stream beside the messages, which the other side gets from `accept_stream`.
    pub async fn open_stream(&self) -> Result<Stream, Error> {
        let (mut send, recv) = self
            .pipe
            .connection
            .open_bi()
            .await
            .map_err(|e| Error::Stream(e.to_string()))?;
        send.write_all(&[OPENING])
            .await
            .map_err(|e| Error::Stream(e.to_string()))?;
        Ok(Stream { send, recv })
    }

    /// The next stream the other side opened; None once either side closed the connection.
    pub async fn accept_stream(&self) -> Result<Option<Stream>, Error> {
        let (send, mut recv) = match self.pipe.connection.accept_bi().await {
            Ok(streams) => streams,
            Err(iroh::endpoint::ConnectionError::ApplicationClosed(closed))
                if closed.error_code == VarInt::from_u32(DONE) =>
            {
                return Ok(None);
            }
            Err(iroh::endpoint::ConnectionError::LocallyClosed) => return Ok(None),
            Err(e) => return Err(Error::Stream(e.to_string())),
        };
        recv.read_exact(&mut [0u8])
            .await
            .map_err(|e| Error::Stream(e.to_string()))?;
        Ok(Some(Stream { send, recv }))
    }

    pub async fn abort(self) {
        self.pipe.abort().await;
    }

    pub async fn close(self) {
        let mut send = self.send.into_inner();
        if send.finish().is_ok() {
            let _ = tokio::time::timeout(CLOSE_WAIT, send.stopped()).await;
        }
        self.pipe.connection.close(VarInt::from_u32(DONE), b"done");
        self.pipe.endpoint.close().await;
    }
}

/// A byte stream beside a channel's messages: it ends when either side shuts its writing down.
pub struct Stream {
    send: SendStream,
    recv: RecvStream,
}

impl Stream {
    #[must_use]
    pub fn into_split(self) -> (SendStream, RecvStream) {
        (self.send, self.recv)
    }
}

impl AsyncRead for Stream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        Pin::new(&mut self.recv).poll_read(cx, buf)
    }
}

impl AsyncWrite for Stream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        Pin::new(&mut self.send)
            .poll_write(cx, buf)
            .map_err(io::Error::other)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.send).poll_flush(cx)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.send).poll_shutdown(cx)
    }
}

fn take_frame(received: &mut Vec<u8>) -> Result<Option<Vec<u8>>, Error> {
    let Some(header) = received.first_chunk::<HEADER>() else {
        return Ok(None);
    };
    let len = u32::from_be_bytes(*header) as usize;
    if len > MAX_MESSAGE {
        return Err(Error::Stream(format!(
            "the other side sent a {len}-byte message, over the {MAX_MESSAGE}-byte limit"
        )));
    }
    if received.len() < HEADER + len {
        return Ok(None);
    }
    let message = received[HEADER..HEADER + len].to_vec();
    received.drain(..HEADER + len);
    Ok(Some(message))
}

fn ended(received: &[u8]) -> Result<Option<Vec<u8>>, Error> {
    if received.is_empty() {
        Ok(None)
    } else {
        Err(Error::Stream("the other side stopped mid-message".into()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(message: &[u8]) -> Vec<u8> {
        let mut out = u32::try_from(message.len()).unwrap().to_be_bytes().to_vec();
        out.extend_from_slice(message);
        out
    }

    #[test]
    fn frames_come_out_whole_and_in_order() {
        let mut received = frame(b"one");
        received.extend(frame(b""));
        received.extend(&frame(b"three")[..5]);
        assert_eq!(
            take_frame(&mut received).unwrap().as_deref(),
            Some(&b"one"[..])
        );
        assert_eq!(
            take_frame(&mut received).unwrap().as_deref(),
            Some(&b""[..])
        );
        assert_eq!(take_frame(&mut received).unwrap(), None);
        received.extend(&frame(b"three")[5..]);
        assert_eq!(
            take_frame(&mut received).unwrap().as_deref(),
            Some(&b"three"[..])
        );
        assert_eq!(received, Vec::<u8>::new());
        assert_eq!(take_frame(&mut Vec::new()).unwrap(), None);
    }

    #[test]
    fn a_stream_may_only_end_between_messages() {
        assert_eq!(ended(&[]).unwrap(), None);
        assert!(ended(&[0, 0]).is_err());
    }

    #[test]
    fn an_oversized_frame_is_refused_before_it_arrives() {
        let mut received = u32::try_from(MAX_MESSAGE + 1)
            .unwrap()
            .to_be_bytes()
            .to_vec();
        assert!(take_frame(&mut received).is_err());
    }
}
