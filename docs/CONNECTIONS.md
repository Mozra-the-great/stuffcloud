# Slow clients and floods: what the reverse proxy does and what `app` does

Somebody can open connections and say nothing, send half a request, or not take an answer. Each costs little, and many of them keep others out. `app` has bounds against that, which need no setting:
[ADR 0070](adr/0070-limits-of-connections-and-slow-clients.md) has the numbers and the reasons.

## What `app` does

- It has 512 connections and 480 requests at once: 192 for clients that are not logged in, 256 for accounts (64 for one account), 32 for `/healthz`, `/readyz` and `/metrics`. When the places of one kind are taken, the client goes that has kept the server waiting
  for the longest. So the health check answers and people work while strangers hold all of theirs.
- The head of a request has 10 seconds and 64 KiB. A JSON body may keep the server waiting for 10 seconds, and a second longer for each KiB that is here. An answer that nobody takes ends after 30 seconds.
- Uploads, archives, copies of accounts and texts have limits of their own and may take long.
- It stops within 8 seconds. Give it a little more before it is killed; the 10 seconds of `docker stop` are enough.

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
| `account_full` | one account sent more than 64 requests at once, usually a script |

The log has a line for each reason, once a minute at most, without addresses. Those are in the log of the proxy, if you keep one.
