use crate::error::Result;
use crate::platform::{AsyncSocket, AsyncSocketFuture, Listener};
use std::path::Path;

pub trait Network {
    // Opens a loopback connection to `port`.
    fn connect_stream(&self, port: u16) -> AsyncSocketFuture<'_>;
    // Opens a connection to the Unix domain socket at `path`.
    fn connect_socket(&self, path: &Path) -> Result<Box<dyn AsyncSocket>>;
    // Takes a free loopback port from the host and reports its number.
    fn bind_port(&self) -> Result<u16>;
    fn bind_socket(&self, path: &Path) -> Result<Box<dyn Listener>>;
}
