use crate::platform::{AsyncSocket, AsyncSocketFuture, Listener};
use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::thread;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::runtime::Handle;
use tokio::sync::{Mutex, mpsc};
use tokio_util::io::SyncIoBridge;

const BUFFER_SIZE: usize = 64 * 1024;
const ACCEPT_QUEUE: usize = 16;
const ACCEPT_RETRY: Duration = Duration::from_millis(100);

// Tokio lacks Unix sockets on Windows, so async use pumps the socket through a duplex.
pub struct UnixStream {
    socket: socket2::Socket,
    bridge: Option<DuplexStream>,
}

impl UnixStream {
    pub fn new(socket: socket2::Socket) -> Self {
        Self {
            socket,
            bridge: None,
        }
    }

    fn get_bridge(&mut self) -> io::Result<Pin<&mut DuplexStream>> {
        let bridge = match self.bridge.take() {
            Some(bridge) => bridge,
            None => self.start_bridge()?,
        };
        Ok(Pin::new(self.bridge.insert(bridge)))
    }

    fn start_bridge(&self) -> io::Result<DuplexStream> {
        let (outer, inner) = tokio::io::duplex(BUFFER_SIZE);
        let (inner_read, inner_write) = tokio::io::split(inner);
        let handle = Handle::current();
        let to_duplex = SyncIoBridge::new_with_handle(inner_write, handle.clone());
        let from_duplex = SyncIoBridge::new_with_handle(inner_read, handle);
        // Signal EOF, the other half keeps the duplex open
        Self::spawn_pump(self.socket.try_clone()?, to_duplex, |mut duplex| {
            duplex.shutdown().ok();
        });
        // Wakes the thread blocked in socket read
        Self::spawn_pump(from_duplex, self.socket.try_clone()?, |socket| {
            socket.shutdown(Shutdown::Both).ok();
        });
        Ok(outer)
    }

    fn spawn_pump<R, W>(mut from: R, mut to: W, finish: impl FnOnce(W) + Send + 'static)
    where
        R: Read + Send + 'static,
        W: Write + Send + 'static,
    {
        thread::spawn(move || {
            io::copy(&mut from, &mut to).ok();
            finish(to);
        });
    }
}

impl AsyncRead for UnixStream {
    fn poll_read(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        self.get_bridge()?.poll_read(context, buf)
    }
}

impl AsyncWrite for UnixStream {
    fn poll_write(
        mut self: Pin<&mut Self>,
        context: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<io::Result<usize>> {
        self.get_bridge()?.poll_write(context, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_bridge()?.poll_flush(context)
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.get_bridge()?.poll_shutdown(context)
    }
}

pub struct UnixListener {
    receiver: Mutex<mpsc::Receiver<Box<dyn AsyncSocket>>>,
}

impl UnixListener {
    pub fn spawn(listener: socket2::Socket) -> Self {
        let (sender, receiver) = mpsc::channel::<Box<dyn AsyncSocket>>(ACCEPT_QUEUE);
        thread::spawn(move || {
            loop {
                let Ok((socket, _)) = listener.accept() else {
                    thread::sleep(ACCEPT_RETRY);
                    continue;
                };
                let client = Box::new(UnixStream::new(socket));
                if sender.blocking_send(client).is_err() {
                    break;
                }
            }
        });
        Self {
            receiver: Mutex::new(receiver),
        }
    }
}

impl Listener for UnixListener {
    fn accept(&self) -> AsyncSocketFuture<'_> {
        Box::pin(async move {
            let client = self.receiver.lock().await.recv().await;
            client.ok_or_else(|| io::Error::from(io::ErrorKind::BrokenPipe).into())
        })
    }
}
