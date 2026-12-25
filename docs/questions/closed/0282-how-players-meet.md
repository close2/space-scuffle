# Q0282: How do two players find each other for a network match?

- **Asked:** 2026-12-22
- **Blocking:** no
- **Default until answered:** (a), one player hosts and the other types the address

## Question

The next milestone is a match between two clients over a network. The protocol (branch `lockstep`, plan
`2026-12-22-lockstep-multiplayer`) is the same for all three ways below, so a later change costs a new screen or a server,
not a new protocol. What differs is what a player has to do, and whether the project runs a server.

- **(a) Host and join by address (default).** One player presses "Host" and tells the other the address; the other types
  it. It works at once in a home network. Over the internet the host must open a port in the router, which not everyone
  can. No cost and no server.
- **(b) A relay server the project runs.** The host gets a short code, the other types it, and all traffic goes through our
  server. It works behind every router and keeps the players' addresses from each other. It costs a small server every
  month, someone to look after it, and some extra delay.
- **(c) A platform's service,** such as Steam's lobbies and relay. Friends join through the platform. It needs an account
  with the platform, a fee, and its library in the client.

Recommendation: (a) for the first playable version, then (b) if people outside one home network are to play.

## Answer


(a) for now: host and join by address (owner, 2026-12-22). Later probably (c), a platform's service, but only one without a fee.

## Resolution

(a) is built: "Host a match" and "Join a match" on the setup screen, bbf77bdc0, with the lockstep core of 0472d6e25. On
`main` since 2026-12-25. A platform's service without a fee stays a possible later step. Closed 2026-12-25.
