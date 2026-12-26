# ADR 0070: `app` has a limited number of connections and requests, and whoever has kept it waiting the longest makes room

- Status: Accepted; partly superseded by [ADR 0075](0075-seeing-and-ending-single-sessions.md) (two more routes have kept places)
- Date: 2026-12-26
- Decided in: issue [#541](https://github.com/Mozra-the-great/stuffcloud/issues/541). The owner has not confirmed the numbers yet
- Addendum of 2026-12-26 ([#547](https://github.com/Mozra-the-great/stuffcloud/issues/547)): slowness counts for each answer, and the owner has room next to a stolen session
- Goes on where [#532](https://github.com/Mozra-the-great/stuffcloud/issues/532) ended, which bounded the memory of one JSON body

## Context

- Nothing in `app` limited how many connections and requests are open at once. `axum::serve` takes whatever comes and has no time limit for a head.
- Behind a reverse proxy **all connections come from one address**, so a bound for each address holds for everybody together. `X-Forwarded-For` counts only from a proxy that is
  listed (`STUFFCLOUD_TRUSTED_PROXIES`), and only after the head was read.
- Uploads, the copy of an account and texts may take long, and have places and a lowest speed of their own (ADR 0057, 0058, 0067).

Measured before the change, with a release build, 300 clients that wait, `MALLOC_ARENA_MAX=2`, idle 68 MB, Caddy 2.11.9 with `serving.caddy`:

| What a client does | Directly: memory for each, and how long | Behind Caddy |
|---|---|---|
| Says nothing | 4 KB, no end within 40 s | does not reach `app` |
| Half a head of 1 KB | 7 KB, no end | does not reach `app` |
| Half a head of 60 KB, 300 KB | 64 KB, 250 KB, no end | does not reach `app` |
| Half a body of a login (8 of 16 KB) | 15 KB, 30 s | the same: Caddy hands a body on while it arrives, on a connection of its own for each |
| Asks for `/api/v1/openapi.json` and does not take the answer | **2.7 MB, no end**: 862 MB in all, and `/healthz` did not answer within 5 s | **the same**: 843 MB |

The last row was not in the issue. Each answer made the whole document again, and it waited in memory for its client.

## Decision

1. **Whoever has been waited for the longest makes room.** When all places are taken, the one who comes gets in and the oldest of those that the server waits for goes. An honest client has sent its head, or its login, within moments. So
   whoever wants to keep others out has to begin anew faster than they need for that, instead of only holding on. It needs no address.
   - Bytes that trickle in do not make anybody younger: one body has one place in the line, and so has one head.
   - **A request that the server is working on never goes for another one.**
2. **512 connections.** Those without a request can go: before the first one, in half a head, between two requests. When every connection has a request, the new one is closed. That does not happen as long as decision 3 holds, because
   all places for requests are fewer (480). `app` serves HTTP/1.1, so behind a proxy one connection is one request.
   - **A connection whose client is still taking an answer of one piece is one without a request**, so under a flood of connections such an answer can be cut off. They go in the order of their age, as all others. To let the unused ones go first
     would be easy, and worse: whoever holds some hundred connections with answers that are not taken would then keep them, and every new client would be the first to go before its head is here.
3. **A request has a place from the moment in which it is allowed until hyper has all of its answer**, and who asks decides out of which pool:

   | Who | Places | When all are taken |
   |---|---|---|
   | Not logged in, a login itself too, and the edit link of a text ([ADR 0069](0069-edit-links-of-texts.md), decision 9) | 192 | the one goes whose JSON body has been awaited for the longest |
   | Accounts, with a session or a token | 256, and 64 for one account | the same. When it is the account that has no more, one **of this account** goes |
   | `/healthz`, `/readyz`, `/metrics` | 32 | as for strangers |

   So strangers never take a place from somebody who is logged in, and neither of them one from the health check. When nobody can go, the answer is `429` with `Retry-After`: for an account, when the server is working on all 64.
   - **Somebody with a stolen token cannot lock the owner out** by holding half requests, however few or many rights it has: the next request of the owner sends one of them away. What else a token can hold has limits of its own, and all of it together
     is less than half of the 64: four uploads, five bodies and five answers with a text, four requests for files, one copy, and nine passwords of sites that wait to be hashed.
   - **hyper takes an answer of one piece at once**, before the client has read any of it, and then the request is over for `app`. Only an answer that is sent while it is made (a copy, a text) keeps its place until the last piece. So the places do not bound the
     clients that do not take an ordinary answer. The number of connections does, and the limit for answers in decision 4.
   - **Uploads, copies and texts are among the requests of accounts, never go for another one, and are not measured by the speed of JSON bodies.** Their own limits (32 uploads and 16 copies in all, 4 and 1 for one account, and those of ADR 0067) are so much
     lower that more than 100 places are always left for everything else.
4. **Time, and what a client may be slow with:**

   | What | Limit |
   |---|---|
   | The head of a request | 10 s from its first byte; for the first one from the beginning of the connection. 64 KiB, as in `edge` |
   | The pause between two requests | 150 s from the last part of the answer, longer than Caddy keeps a connection that nobody uses (120 s). So the proxy hangs up first, and no request meets a connection that is just being closed |
   | A JSON body | it may keep the server waiting for 10 s, and a second longer for each KiB that is here. The time limit for the request stays |
   | An answer | 30 s without a byte taken, and 8 KiB/s after five minutes. Looser than every limit that a copy or a text has, so it cuts off none of them |

   A login has some hundred bytes and needs one packet. The slowest line that sends a body of 16 KiB in time has 5 kbit/s; the time limit for a request alone asked for as much.
5. **What a client sees.** When there is a request, a problem document: `503 timeout` for a body that is too slow, `429 too-many-requests` with `Retry-After` for one that made room or found no place. In half a head there is no request, so the
   connection is closed; so it is when an answer is not taken. A head that is too large gets the bare `431` of the HTTP library.
6. **`/api/v1/openapi.json` is in memory once** and all answers share it.
7. **A stop waits 8 seconds for clients and requests at most.** Work on the database or the disk that has begun by then is not cut off, and the process ends after it. Connections without a request are closed at once, requests that run get this time, and what is left is cut off. Before, half a head could hold up the stop until somebody killed the process, which
   `docker stop` does after 10 seconds. An upload that is cut off leaves nothing, as when its client goes away, and a publish that has begun is finished at the next start (ADR 0056).
8. **For the operator**: `stuffcloud_connections_open`, `stuffcloud_clients_turned_away_total` by reason, and one line a minute in the log for each reason, without an address or an account.
9. **The numbers are constants** (`ConnectionLimits`, `RequestLimits`), not settings. They are bounds against abuse, not a size that somebody has to choose, and a variable can be added without breaking anything.
10. **`edge` keeps its own code** (ADR 0060). Its connections have one request each and 15 seconds for everything, so a number of places and a timeout are all it needs. `app` keeps connections, has requests that take an hour, and knows who
    asks. Only the call of the HTTP library is the same, which is no reason for a crate that both processes depend on.

The same measurement afterwards, 300 clients again. `/healthz` and a request of a stranger through Caddy took one or two milliseconds in every row:

| | Directly | Behind Caddy |
|---|---|---|
| Says nothing, half a head of 1 KB or 60 KB | the same memory, over after 10 s | does not reach `app` |
| Half a head of 300 KB | `431` as soon as 64 KiB are there | does not reach `app` |
| Half a body of a login | 192 are held, the first 108 get their `429` at once and the others `503` after 18 s | 192 are held |
| Does not take the document of the API | 73 to 117 MB for the whole process instead of 862 MB | 116 MB instead of 843 MB |

The document of the API now fits into the buffers of the system (it has about 400 KB), so `app` is done with it whether somebody reads it or not.

## Consequences

- Positive: a login works while strangers hold every place for strangers, also from one address, and also behind a proxy.
- Positive: no client can hold up a stop.
- Negative: while all places are taken, somebody who is honest and slow can be the one who goes. An attacker who begins `r` requests a second leaves a stranger `192 / r` seconds for the body.
- Negative: more than 64 requests of one account that the server works on at once get a `429`, also when all of them are quick.
- Negative: hyper has to be told about the end of an answer, because by itself it listens again only when something arrives. A test holds this (`an_unused_connection_ends`).

## Open points

- **A flood of whole requests** is another matter: it takes no waiting, and only the work of each request bounds it (the throttles of the logins, the paces of tokens). A request is looked at for its session before it has a place, so a flood of made-up
  sessions costs a look into the database each.
- **Several accounts together** can fill the 256 places of accounts, if the server is at work for all of these requests. An admin uses the same places, in the browser and with a token. When they are full, only the command line on the host is certain to work, for
  example to disable an account.
- **The memory of answers of one piece that nobody takes** is bounded by the 512 connections and their time only. Those that need no login are small or shared (decision 6).
- **Caddy itself has no bound for connections.** `docs/CONNECTIONS.md` says what an operator can do. The tunnel listener does not lead to `app`.
- The numbers stay constants for now. Whether they fit will show in use; the metrics of decision 8 say when they do not.

## Alternatives considered

- **A number of places and a queue**, as in `edge`: with clients that hold their place as long as they may, everybody else waits for that long, the health check too.
- **A bound for each address**: behind a proxy it is one bound for everybody. With the address that a listed proxy names it would work, but only after the head, and it does not stop many addresses. The rule of decision 1 does both.
- **A bound in the proxy only**: whoever reaches the port of `app` goes past it, and Caddy hands bodies on while they arrive. Its `request_buffers` would hold them back, but the same route block takes uploads of any size.
- **`header_read_timeout` of hyper**: one time for the pause between two requests and for the head. Short enough for a head, it would hang up on connections that the proxy still wants to use.
- **Less memory for an answer by sending it in pieces**: only the document of the API was large and the same for everybody.

## Links

- SPEC section 11; ADR 0049 (Caddy), 0057, 0058, 0060, 0067; `docs/CONNECTIONS.md`.

## Addendum: slowness for each answer, and room for the owner next to a stolen session (2026-12-26, #547)

Two security reviews of the change above found what was left. The first point was found by reading, the other two were measured with a debug build on localhost: one session of an account floods, and its owner works from another session.

| | Before | Now |
|---|---|---|
| 150 clients send half bodies all the time. The owner sends 50 bodies in two parts, 0.3 s apart | 50 of 50 pushed out | 0 of 50 |
| The same, and next to it single half requests of a token, one after the other | not measured; 11 of 50 while only senders with as many places as the new one went first | 0 of 50 |
| 200 clients send complete requests (`GET`) all the time. The owner withdraws a token 200 times | 85 refused | 0 |
| The same with 200 clients that withdraw a token themselves | 89 refused | 0 |

1. **How slowly a client takes an answer counts for each answer** (number 4 of the decision has the limits). Before, it was one sum for the connection: after 400 MB taken quickly somebody could be slow for hours, and behind a proxy somebody could be cut off for the slowness
   of the one before. Now it begins anew with a request that comes when everything before was sent. **A request that comes earlier changes nothing**: with HTTP/1.1 a client may send the next requests before it has the answer, and could buy time with them otherwise.
   Whoever takes one answer to its end and asks for the next has the time for a new one, as on a new connection. The number of connections bounds that.
2. **Whose body goes when an account has all its 64 places** (number 3 of the decision) depends on how many of them the session or token that comes has already:
   - **A quarter or more (16): its own body that has been awaited for the longest**; when none of its own is awaited, one of a session or token that has more places than itself; otherwise it gets the `429`.
   - **Fewer: one of another session or token**: first of those with a quarter or more, then of those that have at least as many places as itself, then of the others; when there is none, one of its own. So the first request of a session
     takes from a flood too, and a thief cannot push out the owner with single requests of a token next to a session that floods with half requests.

   So a flood out of one session ends its own requests. The owner does not lose an own request to the next own one either, as they would if every session made room itself.
   Several floods in one account take from each other before they take from the owner, as long as the owner has fewer places than they have. **Several sessions or tokens with fewer than 16 places each are not covered**: five of them can fill an account, and then the oldest body can go, as before. Nor is a flood of whole requests: they are at work and none of them can go, so while they hold all places a request of another session or token ends the oldest awaited body.
3. **A few places are kept for ending something**: 16 on top of the others, 4 for one account and 1 for one session or token. A request gets one when it finds no other place, and only on these routes:
   - `DELETE /api/v1/auth/session` and `DELETE /api/v1/auth/sessions` (sign out, here and everywhere, there with all tokens and edit links if that is wanted),
   - `DELETE /api/v1/tokens/{name}` and `DELETE /api/v1/tokens` (withdraw one API token or all),
   - `DELETE /api/v1/sites/{domain}/{name}/text/edit-link` (withdraw an edit link).

   **Nothing else can take them.** A test asks every route of the API with an account that has no places. None of the five takes a body, so nobody holds such a place for longer than the server needs. One session has only one of the 4 because these routes can be flooded too.
   With these places there are 496 for requests, still fewer than the 512 connections.
4. **The ways in always take a place of strangers**, whatever cookie comes with them: the login with its second step, with a passkey or a provider, the registration and the password reset (every public `POST`). A browser sends the cookie of a stolen
   session along, so the login of the owner counted for the very account that somebody kept busy. Nobody wins anything by it, because whoever floods can leave the cookie out. The public `GET`s stay with the account.

Consequences:

- Positive: whoever has a session of their own can always throw out somebody with a stolen session or token.
- Negative: **when the thief has the very session of the owner** (a stolen cookie), the server cannot tell them apart. Then the owner's bodies are still pushed out (50 of 50, as before), and the thief can take the kept place of that session (97 of 200 refused when the thief floods the same route, none with `GET`). **So sign out first and then log in**: signing out has a kept place, works after another try when it is taken, and ends the session of the thief too.
- Negative: a session with 16 requests or more gets a `429` where an own request is not awaited and nobody has more, also when a smaller session has some that are.
- Negative: four sessions or tokens that flood the five routes at once can take all 4 kept places. Trying again helps, because each is taken for moments only.
- Withdrawing the tokens of others, disabling an account and changing the password have no kept places. The first two are the work of an admin, who can sign out everywhere first. The third takes a body and a password check.

Alternatives:

- **A pace for sessions**, as tokens have one: the web UI sends many requests at once when a page opens, and a pace that lets those through does not bound how many run at the same time. It would also slow the owner down when the session is the same.
- **The own session always goes first**: then the second request of the owner pushes out the first one, while the flood keeps its places.
- **Whoever has the most places always goes**: then an owner with one request more than each of many tokens would be the one, and a page that sends some requests at once could not finish.
- **Kept places out of the 64**: fewer for everybody, for something that is hardly ever needed.
