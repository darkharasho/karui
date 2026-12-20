//! `uiSend(command)` and `uiNext()`: the JS side of the UI link (`port.rs`).

use std::cell::RefCell;
use std::rc::Rc;

use karui_js::{LocalBoxFuture, OpError, OpRegistry, OpState, OpValue, Runtime};
use tokio::sync::mpsc::UnboundedReceiver;

use crate::port::{UiPort, UiSender};
use crate::protocol::{UiCommand, UiEvent};

/// The command half of the port, kept in the op state.
pub(crate) struct Commands(pub(crate) UiSender);

/// The event half, taken out of the state while `uiNext` waits on it.
pub(crate) struct Events(pub(crate) UnboundedReceiver<UiEvent>);

/// Puts `port` where the ops find it.
pub(crate) fn install(runtime: &mut Runtime, port: UiPort) {
    let UiPort { sender, events } = port;
    runtime.put_state(Commands(sender));
    runtime.put_state(Events(events));
}

pub(crate) fn register(registry: &mut OpRegistry) {
    registry.sync("uiSend", ui_send);
    registry.async_op("uiNext", ui_next);
}

/// `uiSend(command)`: queues a command for the UI. Returns `false` when the UI has gone.
fn ui_send(state: &mut OpState, args: Vec<OpValue>) -> Result<OpValue, OpError> {
    let command = UiCommand::from_op_value(args.first().unwrap_or(&OpValue::Undefined))?;
    let Some(Commands(sender)) = state.extra::<Commands>() else {
        return Err(OpError::with_code("ERR_RUSTRON_NO_UI", "no UI is attached"));
    };
    Ok(OpValue::Bool(sender.send(command)))
}

/// `uiNext()`: resolves with the next event, or `null` when the UI has closed its end.
fn ui_next(
    state: Rc<RefCell<OpState>>,
    _: Vec<OpValue>,
) -> LocalBoxFuture<'static, Result<OpValue, OpError>> {
    Box::pin(async move {
        let events = state.borrow_mut().take_extra::<Events>();
        let Some(Events(mut rx)) = events else {
            return Err(OpError::with_code(
                "ERR_RUSTRON_NO_UI",
                "no UI is attached, or uiNext is already waiting",
            ));
        };
        let next = rx.recv().await;
        state.borrow_mut().put_extra(Events(rx));
        Ok(match next {
            Some(event) => event.to_op_value(),
            None => OpValue::Null,
        })
    })
}
