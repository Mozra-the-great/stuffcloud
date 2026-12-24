# ADR 0051: TLS from the tunnel connector to Caddy

- Status: Accepted
- Date: 2026-12-24
- Decided in: issue [#47](https://github.com/Mozra-the-great/stuffcloud/issues/47) (H-03), by the owner. Supersedes decision 8 of
  [ADR 0049](0049-how-caddy-learns-which-sites-exist.md) (plain HTTP from the connector).

## Context

The tunnel provider ends the visitor's TLS, its connector brings the request to the tunnel listener of Caddy. ADR 0049 left that last step
unencrypted: one host, one internal network. That holds only as long as nobody else is in that network. A container that is added to it by
mistake or taken over could read what visitors send to public sites (the password of a site, its cookie), or pose as Caddy.

Encryption alone does not help against somebody who poses as Caddy, so the connector has to check who answers. For that it needs a certificate that
fits, without a public name for something that is not public, and without anybody renewing it by hand.

What the programs offer (Caddy 2.11.9, cloudflared 2026.12.2, documentation and source read on 2026-12-24):

- Caddy can be a certificate authority. It makes a root (valid for ten years), an intermediate certificate (seven days) and the certificate of the
  listener (twelve hours), and renews the last two by itself, under the same root. It does not renew the root.
- cloudflared checks the certificate of an `https` service unless `noTLSVerify` is set. `caPool` names a file with an authority to trust in addition to the
  public ones, `originServerName` the name to ask for and to expect. Both can be set for locally and for remotely managed
  tunnels. It reads the file when it loads its configuration, not again later.

## Decision

1. **The tunnel listener speaks TLS 1.3 and nothing else.** Plain HTTP gets `400` from the server itself, before any rule of ours. There is no
   HTTP/3, because the connector speaks TCP.
2. **The certificate comes from an authority of Caddy's own, `stuffcloud-tunnel`,** which signs nothing else. No other internal certificate of
   the same Caddy is accepted in its place.
3. **The name in it is `tunnel.stuffcloud.internal`, the same for every instance.** `.internal` is reserved for private use, so no public authority
   gives anybody a certificate for it; that matters because the connector goes on trusting the public ones. Nothing has to resolve it. The authority signs no other
   name. Whoever asks for one gets no connection, or the public certificate of that name if the same Caddy has it, which is not what the connector expects.
4. **`Host` stays the name of the site** and decides what is served, as before. The name of the certificate says nothing about the request.
5. **The connector gets one file, the root certificate, read-only.** It is mounted out of the storage of Caddy by its path
   (`volume.subpath`, Docker Engine 26 or newer), not as the directory, because the private keys are next to it.
6. **The connector always verifies.** `noTLSVerify` is not an option to fall back to: with it the encryption is worth nothing against somebody who can pose as Caddy.
7. **The storage of Caddy is a volume.** The keys are made at the first start and exist only there: not in the repository, not in an image, not in a log, and
   not in a backup, because new ones cost nothing.
8. **The snippet `stuffcloud_tunnel_tls` of `docker/caddy/serving.caddy` holds 1 to 3,** so every deployment has the same.

Setting for the connector:

| Option of cloudflared | Value |
|---|---|
| service | `https://<Caddy>:<port of the tunnel listener>` |
| `originServerName` | `tunnel.stuffcloud.internal` |
| `caPool` | the path of the mounted `root.crt` |
| `noTLSVerify`, `matchSNItoHost` | leave off. The second one would ask for the name of the site and check the public certificate of its zone instead, if there is one |
| `http2Origin` | either way |

### What happens when

| Event | What follows |
|---|---|
| Certificate or intermediate certificate is renewed | Nothing to do, the root is the same |
| Caddy or the connector starts again | The same |
| New start with empty volumes | Caddy makes a new root before it listens. The connector must start after Caddy (`depends_on` with `service_healthy`), because the file has to exist when it is mounted, and gets the new one. Docker does not remove a volume that a container uses, so the old connector is gone by then |
| Somebody deletes the files inside the volume | The connector knows the old root only and refuses the connection: public sites are down, nothing is open. Creating the connector container again repairs it |
| The root comes to its end after ten years | Caddy warns in its log for the last two of them. An empty volume and a new connector container are a new root |

## Consequences

- Positive: a third party in the network of the two sees no request and cannot answer one.
- Positive: nothing to renew, and no public name or DNS record for the listener.
- Negative: public sites depend on one more thing. When the certificate does not fit, they are down; the LAN listener is not affected.
- Negative: once in ten years somebody has to act. Caddy has no renewal of its root yet.
- Negative: whoever can read the storage of Caddy can pose as the listener. The files are readable for their owner only.
- `edge` and `app` still get plain HTTP from Caddy, and `edge` must still not derive the scheme of a site from the request (ADR 0049).
- The dev stack has a container `connector` in the place of cloudflared, which would need an account. It checks the certificate with `curl`; the serving tests do
  it with a client written in Go, whose settings are the ones that cloudflared makes. The real cloudflared is not part of a test.

## Alternatives considered

- **Plain HTTP** (ADR 0049): right as long as only the two are in the network, and nothing would tell when that ends.
- **`noTLSVerify`:** see decision 6.
- **The wildcard certificate of the site base:** public and renewed already. But there is one per zone and the connector would have to be told a new name
  with each of them, zones for the LAN only have a certificate as well, and a connector that trusts all public authorities trusts everybody who holds such a certificate.
- **An origin certificate of the tunnel provider:** made by hand, valid for years, and for one provider only.
- **A certificate made by a script at the installation:** a key to look after and a date to remember.
- **The root in a volume of its own, copied by a further container:** that container would see the keys, and a copy can be out of date.
- **A certificate of the connector as well** (mutual TLS): cloudflared has no option for it. Who may reach the listener stays a matter of the network.

## Links

- Code: `crates/core/src/caddy.rs` (`tunnel_tls`), `docker/caddy/Caddyfile.dev`, `compose.dev.yml` (`connector`), `tests/serving/test_serving.py`
  (`TunnelTlsTest`, `TunnelRenewalTest`), `scripts/ci/dev_stack_smoke.py`.
- [SPEC 5.4](../SPEC.md#54-listeners-split-horizon-dns-and-the-tunnel); [hosting.md](../security/hosting.md) ZT-12.
- cloudflared: [origin parameters](https://developers.cloudflare.com/cloudflare-one/networks/connectors/cloudflare-tunnel/configure-tunnels/origin-parameters/);
  Caddy: [`tls`](https://caddyserver.com/docs/caddyfile/directives/tls), [`pki`](https://caddyserver.com/docs/caddyfile/options#pki-options).

## Addendum: TLS 1.3 on the whole port (2026-12-24, #492)

Decision 1 held for the fixed name only. Whoever asked for another name, or for none, came to the second block of the listener, which said nothing about TLS, so
Caddy spoke TLS 1.2 there when it had a certificate for that name. The snippet `stuffcloud_tunnel_tls_other` belongs into that block now and
requires TLS 1.3 as well.

What is left: Caddy has one store of certificates for all its listeners. Whoever connects to the tunnel port and asks for the name of a site gets the public
certificate of its zone, if the same Caddy has it for the LAN listener. That tells that the zone exists, to somebody who is in the network of the
connector already and could read the same in the certificate logs. It opens nothing: the site is chosen by `Host`, for the public sites only,
and the connector accepts no certificate but the one of the fixed name.
