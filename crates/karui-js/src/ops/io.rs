//! Byte streams JS reads and writes by resource id: a child's stdio pipes, fetch's response
//! bodies, the request bodies of an http server and net's sockets. `internal/stream_rid.js` wraps
//! them as Node streams and `internal/web/fetch.js` as a ReadableStream.
//!
//! Ops:
//! - `ioRead(rid, size)` resolves to a `Uint8Array` of at most `size` bytes, or `null` at the end
//!   of the stream (or once it is closed). It is weak: while it is pending the stream holds a
//!   liveness handle, ref'd unless JS unref'd the stream, as a libuv handle is active only while
//!   it reads;
//! - `ioWrite(rid, bytes)` resolves once all of `bytes` is written. Like a libuv write request it
//!   keeps the loop alive whether or not the stream is ref'd;
//! - `ioShutdown(rid)` ends the writing side once what was written is flushed, as libuv's
//!   `uv_shutdown`: the peer of a socket reads the end of the stream. A stream that cannot be
//!   half-closed (a Windows named pipe) is closed in both directions instead, so a pending read
//!   resolves to `null`. Like a write it keeps the loop alive;
//! - `ioClose(rid)` closes both directions; a pending read then resolves to `null` and a pending
//!   write fails with `EPIPE`;
//! - `ioRef(rid, refed)` refs or unrefs the stream.

use std::cell::{Cell, RefCell};
use std::future::poll_fn;
use std::io;
use std::pin::Pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};

use bytes::Bytes;
use futures_core::Stream;

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::sync::Notify;

use super::{HandleId, OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.async_op_weak("ioRead", io_read);
    registry.async_op("ioWrite", io_write);
    registry.async_op("ioShutdown", io_shutdown);
    registry.sync("ioClose", io_close);
    registry.sync("ioRef", io_ref);
}

type Reader = Box<dyn AsyncRead + Unpin>;
type Writer = Box<dyn AsyncWrite + Unpin>;

/// One stream's halves and state. Futures borrow a half only inside one poll, so `ioClose` can
/// drop it while a read or write is pending.
#[derive(Default)]
struct IoStream {
    reader: RefCell<Option<Reader>>,
    writer: RefCell<Option<Writer>>,
    /// The tasks of the pending read and write, woken when the stream closes.
    read_waker: RefCell<Option<Waker>>,
    write_waker: RefCell<Option<Waker>>,
    /// The liveness handle of the pending read.
    reading: Cell<Option<HandleId>>,
    unrefed: Cell<bool>,
    /// Whether `ioShutdown` closes the reading side too (the stream cannot be half-closed).
    no_half_close: Cell<bool>,
    /// Set, and `on_close` notified, when the stream is closed, so whatever is still producing
    /// its reader (a fetch waiting for its response) can give up.
    closed: Cell<bool>,
    on_close: Notify,
}

/// The resource-table entry of a stream.
#[derive(Clone)]
pub(crate) struct IoResource(Rc<IoStream>);

impl IoResource {
    pub(crate) fn reader(reader: impl AsyncRead + Unpin + 'static) -> IoResource {
        let stream = IoStream::default();
        *stream.reader.borrow_mut() = Some(Box::new(reader));
        IoResource(Rc::new(stream))
    }

    pub(crate) fn writer(writer: impl AsyncWrite + Unpin + 'static) -> IoResource {
        let stream = IoStream::default();
        *stream.writer.borrow_mut() = Some(Box::new(writer));
        IoResource(Rc::new(stream))
    }

    /// A two-way stream (a socket). `half_close` says whether its writing side can end on its
    /// own; otherwise `ioShutdown` closes both sides.
    pub(crate) fn duplex(
        reader: impl AsyncRead + Unpin + 'static,
        writer: impl AsyncWrite + Unpin + 'static,
        half_close: bool,
    ) -> IoResource {
        let stream = IoStream::default();
        *stream.reader.borrow_mut() = Some(Box::new(reader));
        *stream.writer.borrow_mut() = Some(Box::new(writer));
        stream.no_half_close.set(!half_close);
        IoResource(Rc::new(stream))
    }

    /// A stream whose reader comes later, through [`set_reader`](Self::set_reader). Until then a
    /// read ends at once.
    pub(crate) fn pending() -> IoResource {
        IoResource(Rc::new(IoStream::default()))
    }

    /// Gives the stream its reader, unless it was closed meanwhile (then `reader` is dropped).
    pub(crate) fn set_reader(&self, reader: impl AsyncRead + Unpin + 'static) {
        if !self.0.closed.get() {
            *self.0.reader.borrow_mut() = Some(Box::new(reader));
        }
    }

    pub(crate) fn is_closed(&self) -> bool {
        self.0.closed.get()
    }

    /// Completes once the stream is closed (at once if it is).
    pub(crate) async fn closed(&self) {
        while !self.0.closed.get() {
            self.0.on_close.notified().await;
        }
    }
}

/// A stream of byte chunks (an HTTP body) as an `AsyncRead`, for an io stream JS reads.
pub(crate) struct StreamReader<E> {
    stream: Pin<Box<dyn Stream<Item = Result<Bytes, E>>>>,
    to_io: fn(E) -> io::Error,
    /// What is left of the last chunk.
    chunk: Bytes,
}

impl<E> StreamReader<E> {
    pub(crate) fn new(
        stream: impl Stream<Item = Result<Bytes, E>> + 'static,
        to_io: fn(E) -> io::Error,
    ) -> StreamReader<E> {
        StreamReader {
            stream: Box::pin(stream),
            to_io,
            chunk: Bytes::new(),
        }
    }
}

impl<E> AsyncRead for StreamReader<E> {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        while self.chunk.is_empty() {
            match self.stream.as_mut().poll_next(cx) {
                Poll::Ready(Some(Ok(chunk))) => self.chunk = chunk,
                Poll::Ready(Some(Err(e))) => return Poll::Ready(Err((self.to_io)(e))),
                Poll::Ready(None) => return Poll::Ready(Ok(())),
                Poll::Pending => return Poll::Pending,
            }
        }
        let n = self.chunk.len().min(buf.remaining());
        buf.put_slice(&self.chunk.split_to(n));
        Poll::Ready(Ok(()))
    }
}

fn bad_rid(syscall: &str) -> OpError {
    OpError::sys("EBADF", syscall)
}

fn stream(state: &mut OpState, args: &[OpValue], syscall: &str) -> Result<IoResource, OpError> {
    super::resource_of(state, args, syscall)
}

fn io_read(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> super::LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let started = (|| {
        let size = match args.get(1) {
            Some(OpValue::Number(n)) if *n >= 1.0 && *n <= (1u32 << 30) as f64 => *n as usize,
            _ => {
                return Err(OpError::with_code(
                    "ERR_INVALID_ARG_VALUE",
                    "The \"size\" argument must be a positive number",
                ))
            }
        };
        let mut st = state.borrow_mut();
        let IoResource(io) = stream(&mut st, &args, "read")?;
        if io.reading.get().is_some() {
            return Err(OpError::with_code(
                "ERR_INVALID_STATE",
                "A read is already pending on this stream",
            ));
        }
        let handle = st.ref_handle();
        if io.unrefed.get() {
            st.unref_handle(handle);
        }
        io.reading.set(Some(handle));
        Ok((io, size))
    })();
    Box::pin(async move {
        let (io, size) = started?;
        let mut buf = vec![0u8; size];
        let result = poll_fn(|cx| {
            let mut reader = io.reader.borrow_mut();
            let Some(reader) = reader.as_mut() else {
                return Poll::Ready(Ok(0));
            };
            let mut read_buf = ReadBuf::new(&mut buf);
            match Pin::new(reader).poll_read(cx, &mut read_buf) {
                Poll::Ready(Ok(())) => Poll::Ready(Ok(read_buf.filled().len())),
                Poll::Ready(Err(e)) => Poll::Ready(Err(e)),
                Poll::Pending => {
                    *io.read_waker.borrow_mut() = Some(cx.waker().clone());
                    Poll::Pending
                }
            }
        })
        .await;
        io.read_waker.borrow_mut().take();
        if let Some(handle) = io.reading.take() {
            state.borrow_mut().release(handle);
        }
        match result {
            Ok(0) => Ok(OpValue::Null),
            Ok(n) => {
                buf.truncate(n);
                Ok(OpValue::Bytes(buf))
            }
            Err(e) => Err(OpError::from_io(&e, "read", None)),
        }
    })
}

fn io_write(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> super::LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let started = stream(&mut state.borrow_mut(), &args, "write");
    let bytes = match args.into_iter().nth(1) {
        Some(OpValue::Bytes(b)) => Ok(b),
        Some(OpValue::String(s)) => Ok(s.into_bytes()),
        _ => Err(OpError::with_code(
            "ERR_INVALID_ARG_TYPE",
            "The \"data\" argument must be a string or Uint8Array",
        )),
    };
    let epipe = || io::Error::from(io::ErrorKind::BrokenPipe);
    // As libuv's uv_try_write: write what the OS takes now, during the call, and leave the rest
    // to the future. (Node writes before the loop runs again; a peer that has closed then
    // resets the connection before its FIN is read, as Node's tests expect.)
    let mut written = 0;
    let mut early: Option<io::Error> = None;
    if let (Ok(IoResource(io)), Ok(bytes)) = (&started, &bytes) {
        if io.write_waker.borrow().is_none() {
            let mut cx = Context::from_waker(Waker::noop());
            let mut writer = io.writer.borrow_mut();
            if let Some(w) = writer.as_mut() {
                while written < bytes.len() {
                    match Pin::new(&mut *w).poll_write(&mut cx, &bytes[written..]) {
                        Poll::Ready(Ok(0)) => {
                            early = Some(epipe());
                            break;
                        }
                        Poll::Ready(Ok(n)) => written += n,
                        Poll::Ready(Err(e)) => {
                            early = Some(e);
                            break;
                        }
                        Poll::Pending => break,
                    }
                }
            }
        }
    }
    Box::pin(async move {
        let IoResource(io) = started?;
        let bytes = bytes?;
        if let Some(e) = early {
            return Err(OpError::from_io(&e, "write", None));
        }
        let result = poll_fn(|cx| {
            let mut writer = io.writer.borrow_mut();
            loop {
                let Some(w) = writer.as_mut() else {
                    return Poll::Ready(Err(epipe()));
                };
                if written == bytes.len() {
                    return Pin::new(w).poll_flush(cx);
                }
                match Pin::new(w).poll_write(cx, &bytes[written..]) {
                    Poll::Ready(Ok(0)) => return Poll::Ready(Err(epipe())),
                    Poll::Ready(Ok(n)) => written += n,
                    Poll::Ready(Err(e)) => return Poll::Ready(Err(e)),
                    Poll::Pending => {
                        *io.write_waker.borrow_mut() = Some(cx.waker().clone());
                        return Poll::Pending;
                    }
                }
            }
        })
        .await;
        io.write_waker.borrow_mut().take();
        result
            .map(|()| OpValue::Undefined)
            .map_err(|e| OpError::from_io(&e, "write", None))
    })
}

fn io_shutdown(
    state: Rc<RefCell<OpState>>,
    args: Vec<OpValue>,
) -> super::LocalBoxFuture<'static, Result<OpValue, OpError>> {
    let started = stream(&mut state.borrow_mut(), &args, "shutdown");
    Box::pin(async move {
        let IoResource(io) = started?;
        let result = poll_fn(|cx| {
            let mut writer = io.writer.borrow_mut();
            let Some(w) = writer.as_mut() else {
                // Already shut down, or closed.
                return Poll::Ready(Ok(()));
            };
            match Pin::new(w).poll_shutdown(cx) {
                Poll::Pending => {
                    *io.write_waker.borrow_mut() = Some(cx.waker().clone());
                    Poll::Pending
                }
                ready => ready,
            }
        })
        .await;
        io.write_waker.borrow_mut().take();
        // Dropping the writer ends it for good (and lets the stream close once the reader goes).
        io.writer.borrow_mut().take();
        if io.no_half_close.get() {
            io.reader.borrow_mut().take();
            if let Some(waker) = io.read_waker.borrow_mut().take() {
                waker.wake();
            }
        }
        result
            .map(|()| OpValue::Undefined)
            .map_err(|e| OpError::from_io(&e, "shutdown", None))
    })
}

fn io_close(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    if close(state, &args) {
        Ok(OpValue::Undefined)
    } else {
        Err(bad_rid("close"))
    }
}

/// Closes the stream `args[0]` names, as `ioClose` does. Returns whether there was one.
pub(crate) fn close(state: &mut OpState, args: &[OpValue]) -> bool {
    let Some(IoResource(io)) =
        super::rid_arg(args).and_then(|rid| state.resources.take::<IoResource>(rid))
    else {
        return false;
    };
    io.closed.set(true);
    // A stored permit, so a waiter that is not polling yet still sees it.
    io.on_close.notify_one();
    io.reader.borrow_mut().take();
    io.writer.borrow_mut().take();
    if let Some(handle) = io.reading.take() {
        state.release(handle);
    }
    for waker in [&io.read_waker, &io.write_waker] {
        if let Some(waker) = waker.borrow_mut().take() {
            waker.wake();
        }
    }
    true
}

fn io_ref(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let IoResource(io) = stream(state, &args, "ref")?;
    let refed = !matches!(args.get(1), Some(OpValue::Bool(false)));
    io.unrefed.set(!refed);
    if let Some(handle) = io.reading.get() {
        if refed {
            state.reref_handle(handle);
        } else {
            state.unref_handle(handle);
        }
    }
    Ok(OpValue::Undefined)
}
