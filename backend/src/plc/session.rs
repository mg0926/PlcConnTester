use super::PlcReadResult;
use std::{future::Future, io, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpStream, ToSocketAddrs},
    time::{sleep_until, Instant},
};

pub(super) trait Frame {
    fn bytes(&self) -> &[u8];
    fn header_len(&self) -> usize;
    /// Validate the complete header, including the maximum body size, before reading more.
    fn body_len(&self, header: &[u8]) -> Result<usize, String>;
    fn decode(&self, body: &[u8]) -> Result<Reply, String>;
}

pub(super) enum Reply {
    Values(Vec<u16>),
    Exception(u16, String),
}

pub(super) async fn connect(addr: impl ToSocketAddrs) -> io::Result<TcpStream> {
    let stream = TcpStream::connect(addr).await?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

#[cfg(test)]
#[tokio::test]
async fn ops_poll_live_client_socket_uses_tcp_nodelay() -> io::Result<()> {
    let peer = tokio::net::TcpListener::bind(("127.0.0.1", 0)).await?;
    let client = connect(peer.local_addr()?).await?;
    assert!(client.nodelay()?);
    Ok(())
}

pub(super) fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|b| format!("{b:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

// Keep exactly the bytes received, including partial headers/bodies on error or expiry.
async fn fill<S: AsyncRead + Unpin>(
    stream: &mut S,
    rx: &mut Vec<u8>,
    total: usize,
) -> Result<(), String> {
    let mut buffer = [0; 256];
    while rx.len() < total {
        let size = (total - rx.len()).min(buffer.len());
        let n = stream
            .read(&mut buffer[..size])
            .await
            .map_err(|e| format!("응답 수신 실패: {e}"))?;
        if n == 0 {
            return Err("전체 응답 수신 전 연결이 끊겼습니다.".into());
        }
        rx.extend_from_slice(&buffer[..n]);
    }
    Ok(())
}

pub(super) struct Session<S>(Option<S>);

impl<S: AsyncRead + AsyncWrite + Unpin> Session<S> {
    pub(super) fn new() -> Self {
        Self(None)
    }

    pub(super) async fn poll(
        &mut self,
        frame: &(impl Frame + ?Sized),
        start: Instant,
        timeout: Duration,
        open: impl Future<Output = io::Result<S>>,
    ) -> PlcReadResult {
        let Some(deadline) = start.checked_add(timeout) else {
            return PlcReadResult::failure("잘못된 요청 기한".into());
        };
        let mut rx = Vec::new();
        // The socket lives in the exchange future, never in the owner during an
        // in-flight poll. Cancellation, truncation and late replies retire it.
        let previous = self.0.take();
        let mut connected = previous.is_some();
        let exchange = async {
            let mut socket = match previous {
                Some(socket) => socket,
                None => open.await.map_err(|e| format!("TCP 연결 실패: {e}"))?,
            };
            connected = true;
            socket
                .write_all(frame.bytes())
                .await
                .map_err(|e| format!("요청 송신 실패: {e}"))?;
            let h = frame.header_len();
            fill(&mut socket, &mut rx, h).await?;
            let n = frame.body_len(&rx)?;
            fill(&mut socket, &mut rx, h + n).await?;
            let reply = frame.decode(&rx[h..])?;
            Ok((socket, reply))
        };
        // Tokio's timer can be rounded to a later clock tick. The second check
        // covers a ready I/O future at/after the exact deadline as well.
        let expired = || format!("PLC 요청 타임아웃({}ms)", millis(timeout));
        let outcome = tokio::select! {
            biased;
            _ = sleep_until(deadline) => Err(expired()),
            reply = exchange => if Instant::now() >= deadline { Err(expired()) } else { reply },
        };
        let mut result = PlcReadResult {
            connected,
            elapsed_ms: millis(start.elapsed()),
            raw_tx_hex: hex(frame.bytes()),
            raw_rx_hex: hex(&rx),
            ..Default::default()
        };
        match outcome {
            Ok((socket, reply)) => {
                self.0 = Some(socket);
                result.protocol_responded = true;
                match reply {
                    Reply::Values(values) => {
                        result.read_succeeded = true;
                        result.values = values;
                    }
                    Reply::Exception(code, message) => {
                        result.exception_code = Some(code);
                        result.error = Some(message);
                    }
                }
            }
            Err(error) => result.error = Some(error),
        }
        result
    }
}
