//! Synchronous, single-instrument command processor.

use mini_orderbook::{OrderBook, Price};

use crate::{Command, Event, SequencedCommand, SequencedEvent};

/// A command cannot be processed because it is not the next command in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineError {
    SequenceMismatch { expected: u64, received: u64 },
}

/// Owns one order book and accepts a strictly ordered command stream.
pub struct Engine {
    _instrument_id: String,
    order_book: OrderBook,
    next_sequence: u64,
    commands: Vec<SequencedCommand>,
    journal: Vec<SequencedEvent>,
}

impl Engine {
    pub fn new(instrument_id: impl Into<String>) -> Self {
        Self {
            _instrument_id: instrument_id.into(),
            order_book: OrderBook::new(),
            next_sequence: 1,
            commands: Vec::new(),
            journal: Vec::new(),
        }
    }

    /// Rebuilds engine state by processing a command journal from sequence one.
    pub fn replay(
        instrument_id: impl Into<String>,
        commands: impl IntoIterator<Item = SequencedCommand>,
    ) -> Result<Self, EngineError> {
        let mut engine = Self::new(instrument_id);
        for command in commands {
            engine.process(command)?;
        }
        Ok(engine)
    }

    /// Processes exactly the next command. A sequence mismatch leaves all state unchanged.
    pub fn process(
        &mut self,
        command: SequencedCommand,
    ) -> Result<Vec<SequencedEvent>, EngineError> {
        if command.sequence != self.next_sequence {
            return Err(EngineError::SequenceMismatch {
                expected: self.next_sequence,
                received: command.sequence,
            });
        }

        let sequence = command.sequence;
        self.commands.push(command.clone());
        let events = match command.command {
            Command::Submit(order) => {
                let order_id = order.client_order_id;
                let (fills, rejection) = self.order_book.submit(order);
                let mut events: Vec<_> = fills
                    .into_iter()
                    .map(|fill| SequencedEvent::new(sequence, Event::Trade(fill)))
                    .collect();
                events.push(SequencedEvent::new(
                    sequence,
                    match rejection {
                        Some(rejection) => Event::Rejected {
                            order_id: rejection.order_id,
                            reason: rejection.reason,
                        },
                        None => Event::accepted(order_id),
                    },
                ));
                events
            }
            Command::Cancel { client_order_id } => {
                let event = if self.order_book.cancel(client_order_id) {
                    Event::Canceled {
                        order_id: client_order_id,
                    }
                } else {
                    Event::CancelRejected {
                        order_id: client_order_id,
                    }
                };
                vec![SequencedEvent::new(sequence, event)]
            }
        };
        self.journal.extend(events.iter().cloned());
        self.next_sequence += 1;
        Ok(events)
    }

    pub const fn next_sequence(&self) -> u64 {
        self.next_sequence
    }

    pub fn best_bid(&self) -> Option<Price> {
        self.order_book.best_bid()
    }

    pub fn best_ask(&self) -> Option<Price> {
        self.order_book.best_ask()
    }

    /// Valid commands accepted by the engine, in their processing order.
    pub fn commands(&self) -> &[SequencedCommand] {
        &self.commands
    }

    /// Events emitted by valid commands, in their emission order.
    pub fn journal(&self) -> &[SequencedEvent] {
        &self.journal
    }
}
