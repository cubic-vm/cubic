use crate::error::Result;
use std::io::{Read, Write};
use std::pin::Pin;
use tokio::io::{AsyncRead, AsyncWrite};

pub trait Socket: Read + Write + AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: Read + Write + AsyncRead + AsyncWrite + Unpin + Send> Socket for T {}

pub trait AsyncSocket: AsyncRead + AsyncWrite + Unpin + Send {}

impl<T: AsyncRead + AsyncWrite + Unpin + Send> AsyncSocket for T {}

pub type AsyncSocketFuture<'a> =
    Pin<Box<dyn Future<Output = Result<Box<dyn AsyncSocket>>> + Send + 'a>>;
