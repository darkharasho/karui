//! `writeStdio(fd, data)`: synchronous writes to stdout (1) and stderr (2), as Node does for
//! files and pipes. `data` is a string (written as UTF-8) or a `Uint8Array`.

use std::io::Write;

use super::{OpError, OpRegistry, OpState, OpValue};

pub(super) fn register(registry: &mut OpRegistry) {
    registry.sync("writeStdio", write_stdio);
}

fn write_stdio(_: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let mut args = args.into_iter();
    let fd = args.next();
    let bytes = match args.next() {
        Some(OpValue::String(s)) => s.into_bytes(),
        Some(OpValue::Bytes(b)) => b,
        _ => {
            return Err(OpError::with_code(
                "ERR_INVALID_ARG_TYPE",
                "The \"data\" argument must be a string or Uint8Array",
            ))
        }
    };
    let result = match fd {
        Some(OpValue::Number(1.0)) => write_all(std::io::stdout().lock(), &bytes),
        Some(OpValue::Number(2.0)) => write_all(std::io::stderr().lock(), &bytes),
        _ => {
            return Err(OpError::with_code(
                "ERR_INVALID_ARG_VALUE",
                "The \"fd\" argument must be 1 or 2",
            ))
        }
    };
    result
        .map(|()| OpValue::Undefined)
        .map_err(|e| OpError::from_io(&e, "write", None))
}

fn write_all(mut out: impl Write, bytes: &[u8]) -> std::io::Result<()> {
    out.write_all(bytes)?;
    out.flush()
}
