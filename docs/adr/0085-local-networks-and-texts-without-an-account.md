# ADR 0085: The networks of the operator, and texts without an account

- Status: Accepted
- Date: 2026-12-31
- Decided in: issue [#54](https://github.com/Mozra-the-great/stuffcloud/issues/54). The owner decided that there is a setting for the networks (SF96) and that there are texts without an account (SF101); how they work is a proposal of the pull request
- Closes the first two open points of [ADR 0083](0083-sites-without-an-account.md) and replaces "a text" in its decision 4

## Context

- Hosting without an account works from the local network only (ADR 0083, decision 8). A private address says that a client is there. A global IPv6 address does not, and `100.64.0.0/10` is what providers share among their customers and overlay networks use too. Only the operator knows which of them are theirs.
- Such a setting opens a door to whoever is in the networks. A slip of the finger (`/4` instead of `/48`) must not open it to the internet.
- Texts are stored, rendered and served as sites ([ADR 0067](0067-texts-as-sites.md)). An account changes them through its session, others through an edit link ([ADR 0069](0069-edit-links-of-texts.md)). A site without an account has neither, but a key.

## Decision

### The networks

1. **A field of the settings group `anonymous-sites`**: `networks`, empty by default. It is about nothing but hosting without an account, and there an admin sees it next to what those clients can use. It is not `STUFFCLOUD_TRUSTED_PROXIES`: that one says whose headers are believed, this one says who is at home. API, CLI, declarative configuration, dry run and the page in the admin area come with the group.
   Whoever writes the group has to send the list, like every other field, so an older client is refused instead of emptying it. A stored group from before counts as one without networks.
2. **It widens who is local, and takes no doubt away.** The address of the client may lie in one of the networks, and so may the addresses in the headers that name a client (`X-Real-IP`, `True-Client-IP`, `X-Client-IP`, `X-Original-Forwarded-For`, `Forwarded`): the same list for both. A proxy that is not listed, the mark of Caddy, `CF-Connecting-IP` and a hop in front of the client that is no listed proxy refuse as before. Throttles, paces and the login know nothing of the list.
3. **It is read for every request**, so whoever is taken out of the list is out at once, also with a key. While the group cannot be read there are no such networks; whoever has a private address can still take their site down.
4. **Strict, and written in one way.** An address, a slash and a length, 16 at most. A network with something in its host part (`198.51.100.7/24`) is refused with the network that it lies in, and one in another spelling with the usual one. So what is stored is what somebody meant, and nothing is there twice.
5. **Never the internet.** A block of public addresses has at least /16 (IPv4) or /48 (IPv6). A /48 is what a provider gives one site at most; a shorter prefix is that of a provider with its customers. IPv4 is more generous, because a university or a company can have a /16 of its own. Wider ones are possible only where all of the block is in a range that the internet does not route: the private and link-local ones, and `100.64.0.0/10`.
   `64:ff9b::/32` is refused at any length: behind a translator (NAT64) the whole IPv4 internet comes from there.
   The page and the README say that only networks of one's own belong there. That a /48 is really theirs only the operator knows.

### Texts

6. **The key is the only secret.** `GET` and `PUT /api/v1/anonymous-site/text` read and replace the text of the site of the key. There is **no edit link** beside it, not even from the host: whoever could have one has the key already, and a second secret would be one more to lose and to withdraw. Whoever wants to let somebody else write passes the key on, and with it the right to delete; for less than that there are accounts.
7. **The same promises as every site without an account**, because it is one: internal, drawn name, the headers of anonymous sites, an end that counts from the first publish, a day after which one that was never published goes, the one limit for all of them together, the pace for changes, the block, reports and held names.
   It takes the steps that a text of an account takes, with the key looked up again in each transaction.
8. **A title and files, nothing else.** No pictures from elsewhere, because the server that a picture is on would learn the address of everybody in the network who reads the page: there is a link instead. And no text that can be read once: it needs a visitor whom somebody trusts not to be a program, and it would be an easy way to pass something on that no moderator can look at.
9. **A site is a text or has files, from its first version on.** An account can turn one into the other; a key cannot. Another site costs nothing and leaves nothing behind.
10. **Places.** A text is in memory while it arrives, is rendered and is sent. All clients without an account together have the places that one account has (2 of 8 bodies, 1 of 4 answers with the defaults), however many addresses somebody has. How long somebody held one is counted for each line, so a slow one does not make the others wait longer than the place is taken.

## Consequences

- Positive: a network with global IPv6 addresses hosts without an account over IPv6, and so do the devices of an overlay network.
- Positive: no new secret, no new table, no migration.
- Negative: an operator who enters `100.64.0.0/10` while the provider uses it for its customers lets those in, if they reach the server at all. The README says so.
- Negative: a prefix that the provider changes has to be entered again. Until then the clients are refused, and the old prefix belongs to somebody else: what they could make is internal and temporary.
- Negative: whoever passes the key on so that somebody can write along cannot take it back.
- Negative: a slow client can hold the one answer for all strangers for as long as the patience of an answer goes. The others get a 429 and try again; no account waits.

## Alternatives considered

- **A variable of the deployment for the networks**, like the trusted proxies. Safer against a stolen admin session, which can switch on public sites for accounts anyway. But a prefix changes, and the limits next to it are settings.
- **To take the networks of the interfaces of the server.** Nothing to enter. In a container these are the networks of the container.
- **To warn about wide blocks instead of refusing them.** Nobody reads the warning of a script. An operator who really has more can enter several blocks.
- **An edit link for texts without an account**, as SPEC 8.1 had it ("a secret edit token shown once"). The key is that token.

## Links

- [SPEC 5.3](../SPEC.md#53-sites-names-and-visibility), [8.4](../SPEC.md#84-quotas-admin-adjustable-defaults); [hosting.md](../security/hosting.md)
- [ADR 0067](0067-texts-as-sites.md), [ADR 0069](0069-edit-links-of-texts.md), [ADR 0083](0083-sites-without-an-account.md)
