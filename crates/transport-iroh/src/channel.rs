use iroh::endpoint::{RecvStream, SendStream, VarInt};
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
