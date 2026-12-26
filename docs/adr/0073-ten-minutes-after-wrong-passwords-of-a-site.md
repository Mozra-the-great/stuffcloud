# ADR 0073: Ten minutes at most after wrong passwords of a site

- Status: Accepted
- Date: 2026-12-25
- Decided in: issue [#104](https://github.com/Mozra-the-great/stuffcloud/issues/104), by the owner
- Supersedes the longest wait of a client in decision 8 of [ADR 0060](0060-the-edge-process-and-its-file.md) (60 seconds). Its other numbers stay

## Context

- Whoever gives wrong passwords for a site waits longer each time. With 60 seconds at most, one address could go on guessing about 1440 times a day.
- A wait that is longer than the time until the failures are forgotten would be pointless, and a long wait also hits others who share the address.

## Decision

1. **A client waits for 10 minutes at most.** Everything else stays: 5 wrong passwords are free, then 1 second, doubling, forgotten after 15 minutes. A wait is
   always over at least 5 minutes before the failures are forgotten, so nobody starts anew by waiting.
2. **The line (a /56 of IPv6) stays at 60 seconds.** A /56 is usually one home, but some mobile providers and hosters give each customer a /64 only. Strangers there
   would keep each other out for 10 minutes.

## Consequences

- Positive: one address has about 144 guesses a day after the first ones.
- Negative: people behind one IPv4 address, such as that of an office or of a mobile provider, share the wait. One of them can keep the others there out of a site, with 16 wrong
  passwords in 17 minutes and then one every 10 minutes. This was so before, with one a minute. Access that was given goes on for its 12 hours, and nobody else is affected.
- Negative: whoever has a whole /56 can go on guessing once a minute from fresh /64s, as before.

## Open points

None.

## Alternatives considered

- **10 minutes for the line too**: strangers would lock each other out (decision 2).
- **A longer time until failures are forgotten**: not needed, because the longest wait fits into the 15 minutes.

## Links

- [EDGE.md](../EDGE.md), "How long somebody waits after wrong passwords"; [ADR 0060](0060-the-edge-process-and-its-file.md)
