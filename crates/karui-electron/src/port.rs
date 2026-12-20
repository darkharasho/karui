//! The two ends of the command/event link between the JS thread and the UI thread.
//!
//! The UI thread never waits on the JS thread: commands go through an unbounded `std` channel
//! (followed by the waker, which the host points at its event loop) and events come back through
//! an unbounded Tokio channel that the JS thread's event loop awaits.

use std::sync::mpsc;

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

use crate::protocol::{UiCommand, UiEvent};

/// The JS thread's end.
pub struct UiPort {
    pub(crate) sender: UiSender,
    pub(crate) events: UnboundedReceiver<UiEvent>,
}

/// What queues a command and wakes the UI.
pub(crate) struct UiSender {
    commands: mpsc::Sender<UiCommand>,
    waker: Box<dyn Fn() + Send>,
}

/// The UI thread's end.
pub struct UiHandle {
    /// Commands from JS, oldest first. `try_recv` it when the waker has fired.
    pub commands: mpsc::Receiver<UiCommand>,
    /// Events to JS. Dropping this ends the JS side's event stream (its pump stops).
    pub events: UnboundedSender<UiEvent>,
}

/// A linked pair. `waker` is called after every command is queued.
pub fn channel(waker: Box<dyn Fn() + Send>) -> (UiPort, UiHandle) {
    let (commands_tx, commands_rx) = mpsc::channel();
    let (events_tx, events_rx) = unbounded_channel();
    (
        UiPort {
            sender: UiSender {
                commands: commands_tx,
                waker,
            },
            events: events_rx,
        },
        UiHandle {
            commands: commands_rx,
            events: events_tx,
        },
    )
}

impl UiSender {
    /// Queues `command` for the UI and wakes it. Fails when the UI end is gone.
    pub(crate) fn send(&self, command: UiCommand) -> bool {
        let sent = self.commands.send(command).is_ok();
        (self.waker)();
        sent
    }
}
