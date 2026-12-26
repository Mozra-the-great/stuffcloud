# Slow clients and floods: what the reverse proxy does and what `app` does

Somebody can open connections and say nothing, send half a request, or not take an answer. Each costs little, and many of them keep others out. `app` has bounds against that, which need no setting:
[ADR 0070](adr/0070-limits-of-connections-and-slow-clients.md) has the numbers and the reasons.

## What `app` does

- It has 512 connections and 496 requests at once: 192 for clients that are not logged in, 256 for accounts (64 for one account), 32 for `/healthz`, `/readyz` and `/metrics`, and 16 that are kept for signing out and withdrawing a token or an edit link. When the places of one kind are taken, the client goes whose JSON body
  the server has waited for the longest; when one account has no more, one of its own. Which one depends on the session or token: one with 16 requests or more makes room itself, so a flood
  out of a stolen session does not push out what the owner sends from another one. So the health check answers and people work while strangers hold all of theirs.
- The head of a request has 10 seconds and 64 KiB. A JSON body may keep the server waiting for 10 seconds, and a second longer for each KiB that is here. An answer that nobody takes ends after 30 seconds, and one that is taken too slowly after five minutes at the earliest. That counts for each answer, not for the connection.
- When all connections are taken, the one goes that has been without a request for the longest. A client that is still taking an ordinary answer counts as one without a request, so under a flood of connections a large answer can be cut off. Copies and texts are not.
- Uploads, archives, copies of accounts and texts have limits of their own and may take long.
- When it is told to stop, it waits 8 seconds for clients and requests at most, and then only for work on the database or the disk that has begun. The 10 seconds of `docker stop` are enough, unless that work is slow. When it is killed then, the next start
  puts things in order.

The process needs a file handle for each connection, so its limit (`ulimit -n`) should be 1024 or more, as it is in Docker and with systemd by default.

## What Caddy does

Measured with Caddy 2.11.9 and `docker/caddy/serving.caddy`:

- **Silent clients and half heads stay with Caddy.** It reads the whole head before it asks `app`, and closes the connection after 60 seconds.
- **A body is handed on while it arrives**, on a connection to `app` for each request. So the bounds of `app` count for bodies.
- When `app` ends such a request early, Caddy does not hand the answer on before the client has sent the rest. A client that never does gets no answer, and its connection to Caddy ends after 60 seconds. `app` has its place back at once.
- It keeps connections to `app` for two minutes. `app` waits longer than that, so it does not hang up on one that Caddy is about to use. **With another proxy** set the time for which it keeps unused connections below 150 seconds.

What it does not do: it has no largest number of connections. In a network with people you do not trust, limit that in the firewall, and give a head less time:

```caddyfile
{
	servers <address of the LAN listener> {
		timeouts {
			read_header 10s
		}
	}
}
```

Do not set `read_body` or `write` there: uploads and downloads go through this listener. The tunnel listener needs `read_body 10s` (see the head of `serving.caddy`); it does not lead to `app`.

**Never publish the port of `app`.** Its bounds hold there too, but `/metrics` needs no login.

## When something is wrong

| In `/metrics` | Means |
|---|---|
| `stuffcloud_connections_open` | the open connections. Behind Caddy that is about the number of requests, and a few that are kept |
| `stuffcloud_clients_turned_away_total` by `reason` | who had to go. A few now and then are people on bad lines |
| `head_too_slow`, `body_too_slow`, `answer_too_slow` | the client was too slow |
| `place_needed`, `connection_needed` | all places were taken, and one that was waited for made room. When this grows, somebody holds places on purpose, or the instance is too small for its people |
| `no_place`, `no_connection` | nobody could make room, because the server was at work for all of them. It is overloaded: look at the database, the disk and the processor |
| `account_full` | the server was at work for 64 requests of one account, and there was one more. Usually a script. If the account knows nothing of it, somebody else has its session or a token: sign out everywhere, which ends the session of the other one too, then log in and withdraw the tokens. That works also while all 64 are taken; after a `429` try again |

When the places of accounts are full, an admin gets a `429` too. The command line on the host needs no place, so it works then too, for example to disable an account (`user`) or to withdraw a token (`token`).

The log has a line for each reason, once a minute at most, without addresses. Those are in the log of the proxy, if you keep one.
