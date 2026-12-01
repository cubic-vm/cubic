use std::io::{self, Read, Write};
use std::net::Shutdown;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::thread;
use tokio::io::{AsyncRead, AsyncWrite, DuplexStream, ReadBuf};
use tokio::runtime::Handle;
use tokio_util::io::SyncIoBridge;

const BUFFER_SIZE: usize = 64 * 1024;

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
        self.socket.set_read_timeout(None)?;
        self.socket.set_write_timeout(None)?;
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

impl Read for UnixStream {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.socket.read(buf)
    }
}

impl Write for UnixStream {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.socket.write(buf)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.socket.flush()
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
