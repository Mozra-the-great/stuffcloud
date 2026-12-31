# ADR 0083: Sites without an account

- Status: Accepted
- Date: 2026-12-30
- Decided in: issue [#54](https://github.com/Mozra-the-great/stuffcloud/issues/54). The owner decided what such a site can be (decision 1); everything else is a proposal of the pull request
- Extended by [ADR 0085](0085-local-networks-and-texts-without-an-account.md): networks of the operator count as local, and a key can write a text
- Closes the open points about anonymous sites of [ADR 0053](0053-limits-of-one-account.md) and [ADR 0057](0057-hosting-in-the-running-app.md), and answers for them what [ADR 0078](0078-sites-without-the-right-to-host.md) left out

## Context

- Whoever is in the local network can use the tools without an account, and with the setting of a zone they can host there too. Nobody knows who they are, so nothing they make may reach the internet, stay for good or run a script.
- A site of an account is changed by whoever has the session or a token of the account. Here there is none. Something has to say who may fill, replace and delete the site, and nobody else in the network may.
- A session is also what CSRF protection usually hangs on. Another page that somebody in the network has open can send requests from there, through their browser.
- Limits for each account mean nothing without accounts. The disk, the names and the places for uploads are shared with everybody who has one.

## Decision

1. **What such a site is.** Always internal, in every zone, and no setting makes a public one possible. The setting of a zone (`anonymous_hosting`, off by default) says only whether there are any. It has an end, no JavaScript (`script-src 'none'`), and no program files.
   10 MB and 100 files, which the admin can change. Decided by the owner.
2. **The key.** The answer that makes the site has a random key of 32 bytes, once. The database has its SHA-256, as of every other token, and looks it up by a unique index: there is no comparison with a secret whose time could say something, and nobody guesses 256 bits, so wrong keys need no throttle (as with edit links, [ADR 0069](0069-edit-links-of-texts.md)).
   It is sent as `Authorization: SiteKey <key>`. It is in no address, so in no log, no history and no `Referer`.
3. **The key says which site it is.** The routes are `/api/v1/anonymous-site` and below, without a name in the path. So there is no route on which a key could be tried on another site.
4. **What the key opens:** to look at the site, start a version, send, list and remove its files, publish and drop it, take the site down, put it up, choose another end, delete it. **What has no route cannot be done**: public, a chosen name, a text, a text that can be read once, an archive, a password, an edit link, a transfer to an account.
   The guard lets a key onto its own routes only and treats it like nobody on all others. Below that the types of the database layer keep it out once more: what only accounts can do takes a `SiteOwner`, and a key is none.
5. **No other key, and no way back to a lost one.** Whoever could ask for another key would have to show that the site is theirs, and the key is all there is. The site ends by itself; an admin can delete it earlier. The key holds as long as the site is there, also when its zone is closed: then it can still look, take down, drop a version and delete.
6. **Every write looks the key up again** in its own transaction, so nothing is written for a site that was deleted meanwhile. Every key that opens nothing gets the same 401.
7. **Another page in a browser gets nowhere.** A key is no reason to skip the CSRF check, and neither is having none: every write needs an `Origin` equal to the app's, `Sec-Fetch-Site: same-origin` when the browser sends it, and the CSRF token in a header and a `SameSite=Strict` cookie. No answer has a CORS header, and `Authorization` and `X-CSRF-Token` need one from a foreign page.
   So a page elsewhere can neither make a site through a visitor nor use a key that it knows. A program can, with the two requests that every anonymous write needs.
8. **Only from the local network, also with a key.** The app has no way in from the internet (ADR 0009); this is for the day on which a proxy or a tunnel is pointed at it by mistake. The client has to have an internal address, and every doubt means no: a proxy that is not in `STUFFCLOUD_TRUSTED_PROXIES`, a forwarding header without such a list, no peer.
   `CF-Connecting-IP` means no as well: a connector in the local network would otherwise make its visitors look local. ADR 0009 refused to *tell* the internet from the LAN by such headers, and that stays: here a header only takes a right away, it never gives one. The answer is 403; `GET /api/v1/anonymous-hosting` says `available: false`.
   - **Another proxy in front of Caddy.** Caddy drops the `X-Forwarded-For` of a proxy that is not in its `trusted_proxies` and names that proxy, which has an internal address. So the snippet `stuffcloud_app` says it in a header of its own, `X-Stuffcloud-Unknown-Proxy`, and removes one that came in: when a peer that Caddy does not trust sends any forwarding header, and when one that it trusts sends others but no `X-Forwarded-For` that reaches the app: none at all, an empty one, or one that `Connection` lists, because Caddy drops those. The app treats it like `CF-Connecting-IP`. A proxy that is entered in Caddy and in the app goes on working for local clients.
   - **Without Caddy in between**, every forwarding header (the list `FORWARDING_HEADERS` in `crates/core/src/client_ip.rs`, with `X-Real-IP`, `X-Forwarded-Proto` and `Via`) is a doubt when the peer is not a listed proxy.
   - **A listed proxy that names the client elsewhere** and passes on the `X-Forwarded-For` of the client would let everybody choose their address. So `X-Real-IP`, `True-Client-IP`, `X-Client-IP`, `X-Original-Forwarded-For` and every `for` of `Forwarded` have to name local addresses too, in every line, and what cannot be read counts as not local.
   - What stays with the operator: every listed proxy sets `X-Forwarded-For` itself or appends to it, and the way to the app goes through the snippet. A proxy that writes no header of its own cannot be detected.
   - `100.64.0.0/10` is not local here: providers share it among their customers. For the throttles it stays internal.
9. **A session changes nothing.** `POST /api/v1/anonymous-sites` makes the site as a stranger, also for somebody who is logged in: it belongs to nobody and counts for no account. Whoever wants a site of their own uses `/sites`.
10. **How long.** At most 30 days (settings group `anonymous-sites`, `max_days`, 1 to 365), and never longer than an account can choose. **They count from the first publish**, or a new end every month would keep a site for good. A site that is taken offline during its first publish has begun too, or it would get a second period when it is put up later. Without a choice it is the default of the server, cut to that. A choice that is too late is refused rather than cut.
    A site that is over is kept for one day (an account has 14: it gets a chance to notice), and one that was never published goes a day after it was made, whatever was uploaded meanwhile.
11. **One limit for all of them together**, compared inside the write: 100 sites and 1000 MB, both settings. Without it many clients, or one with many addresses, fill the disk. So strangers can keep other strangers out for a while, and never an account.
    Every file and directory counts 4 096 bytes on top, as for accounts, and the reserve of the disk holds too.
    In the 100 are also the names that are held after such a site, and deleted sites that an open case is about. Otherwise somebody could make a site, report it, delete it and begin again, and fill the list of the moderators.
12. **Names are drawn, never chosen**, so nobody without an account takes a name that somebody else wants or that says something false. Nothing is held after a deletion, unless the site was blocked or reported (ADR 0082).
13. **Paces, in memory and without addresses:** the keys are hashes with a random number of the process. A line (IPv4 address, /56 of IPv6) makes 5 sites and then one in ten minutes, sends 60 changes and then two a minute, and 1000 files and then one a second. A network (/24, /48) has 30 and one a minute, 300 and twelve, 10 000 and ten.
    Taking a site offline, deleting it and dropping a version have none. All of them together have 8 of the 32 places for uploads and 4 of the 16 for other calls of the store, a line 2 of each.
14. **When a zone closes** (its switch for these sites, or the zone itself): the sites are offline at once, nothing can be uploaded, published, put up or given a new end, and they are back when it opens again. Accounts get seven days to react (ADR 0078); here there is nobody to tell, and the switch is what an admin reaches for when something goes wrong.
    The time goes on meanwhile, and what is over is deleted as usual.
15. **Admins and moderators** see these sites in the lists for them, without an owner. Reports, the block, taking down and deleting work as for any other (ADR 0082). A key does not get around a block.
16. **The audit log** says `anonymous` for the site that is made and `site:<id>/key` for what the key does afterwards. That is all there is: nobody can say who it was, and that is wanted (HT-12).

## Consequences

- Positive: nothing about "internal", "ends" or "no script" depends on the page in the browser. There is no field to send, and the place that decides (`core::hosting::may_host`) is the one for every other site.
- Positive: another answer to most of the numbers is a setting, or one constant in `crates/app/src/strangers.rs`.
- Negative: whoever loses the key can only wait. The page has to say so before it is too late.
- Negative: strangers can use up the 100 sites for each other. An admin sees and deletes them.
- Negative: a client in the local network with a global IPv6 address is refused, as no address says whose network it belongs to. Until there is a setting for the networks of the operator (open points), such a network needs an IPv4 or a unique local address for the app.
- Negative: a held name takes its place for 90 days, so strangers who report and delete their own sites can use up the 100 for longer than with sites. An admin releases the names, handles the cases or raises the limit; accounts never notice.
- Negative: **whoever has a blocked site can delete it and make another with the same content under another name.** There is no account to disable. The remedy is the blocklist of contents (part 2 of #55, [ADR 0082](0082-reports-about-sites.md)); until then an admin can close the zone for these sites.
- Negative: a proxy or tunnel in the local network that leads to the app and sends no forwarding header at all looks like a client there. Nothing in a request shows that. What it can make is still internal, without scripts, ends, and counts in the limits.
- Negative: neither does anything show that Docker's userland proxy has replaced the address of a client by the gateway of the container network. It does that when a port is published on IPv6 and the container network has IPv4 only, and then everybody who reaches the machine over IPv6 looks local. The operator gives the network IPv6, or publishes the port on the IPv4 address of the local network only (README, "Sites without an account").
- Negative: clients of an overlay network in `100.64.0.0/10` have to log in, also until there is that setting.
- Negative: without `STUFFCLOUD_TRUSTED_PROXIES` nobody behind a reverse proxy hosts without an account.

## Open points

The owner has decided that all three come. They are there ([ADR 0085](0085-local-networks-and-texts-without-an-account.md) and its addendum):

- A setting in which admins enter their own networks that count as local, for clients with a global IPv6 address or one of `100.64.0.0/10`.
- Texts without an account (SPEC 8.1), written with the key of the site.
- The page in the web app for an upload without an account.

## Alternatives considered

- **The routes of `/sites` for both.** One path less to learn. But then every one of these handlers has to ask whether there is an account, and one that forgets opens a public address. Two sets of routes and one implementation of the upload keep the question out.
- **A cookie that remembers the site.** Nothing to copy for the person. But a cookie is sent by itself, so CSRF would be all that protects it, a site is lost with the browser profile, and a program has none.
- **An edit link (ADR 0069) for it.** Its secret is in an address that is meant to be passed on. The key can delete the site.
- **To bind the site to the address that made it.** An address is shared, changes, and would have to be stored.
- **To cut a lifetime that is too long.** The person reads "90 days" and gets 30.
- **To let accounts take such a site over.** Useful, and a way for content without an owner to become public. It can be uploaded again.
- **Seven days for the sites of a closed zone**, as for accounts. See decision 14.

## Links

- [SPEC 5.2](../SPEC.md#52-zones), [5.3](../SPEC.md#53-sites-names-and-visibility), [8.4](../SPEC.md#84-quotas-admin-adjustable-defaults); [hosting.md](../security/hosting.md) ZT-10, HT-06, HT-12, HT-13, section 6.1
- [ADR 0009](0009-zone-model-and-shared-domain-isolation.md), [ADR 0055](0055-only-names-that-were-in-use-are-held.md), [ADR 0056](0056-the-life-of-a-site.md), [ADR 0061](0061-storage-limits-of-one-account.md), [ADR 0082](0082-reports-about-sites.md)
