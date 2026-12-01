use crate::platform::AsyncSocketFuture;

pub trait Listener: Send + Sync {
    fn accept(&self) -> AsyncSocketFuture<'_>;
}
