# Risk Control Design

## Goal

Create a single-instrument pre-trade risk package inside `matching-engine`. It
accepts client order requests, validates them against a configured notional
limit and the latest market quote, and forwards only accepted commands to the
matching engine boundary.

## Message Contract

All prices are unsigned integer ticks. `price_scale` is a decimal exponent;
for example `price_scale: 4` means `123456` represents `12.3456`. A symbol has
one fixed scale for its lifetime.

NATS subjects:

- `market.quotes.<symbol>`: latest quote, with `bid_ticks`, `ask_ticks`,
  quantities, `ts_ns`, and `price_scale`.
- `risk.orders.<symbol>`: client order request using the matching engine's
  `CommandEnvelope` JSON contract.
- `exec.commands.<symbol>`: exactly the accepted command envelope, unchanged.
- `risk.events.<symbol>`: an accepted/rejected risk decision tagged with the
  source sequence and a machine-readable reason.

## Decision Rules

1. A submit order must have non-zero quantity and, for a limit order, a
   non-zero price.
2. The latest quote must exist, have the configured `price_scale`, and be no
   older than `max_quote_age_ns`.
3. Limit notional is `price_ticks * qty`; market notional uses the latest ask
   for buys and latest bid for sells. Overflow rejects the order.
4. The notional must not exceed `max_notional_ticks`.
5. Cancels bypass quote/notional checks and are forwarded, because canceling a
   resting order reduces exposure.

Each accepted request publishes one `risk.events` acceptance and one unchanged
`exec.commands` message. Each rejected request publishes exactly one
`risk.events` rejection and never reaches `exec.commands`.

## Reliability and Observability

The package is single-threaded per instrument and preserves request sequence.
It keeps counters for quotes received, requests received, accepted, rejected,
and invalid messages. The initial implementation uses core NATS only; it does
not claim durable replay or exactly-once delivery.

## Testing

Unit tests cover stale/missing quotes, notional limits, market-price selection,
cancel forwarding, and integer overflow. A native-NATS integration test starts
the existing local NATS server, publishes a quote plus requests, and verifies
the risk and execution subjects receive the expected messages.
