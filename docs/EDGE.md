# Sites with a password, texts that can be read once and reports about sites: `edge` for operators

A site with a password is served by Caddy, but only after `edge` said yes. So is a text that can be read once. `edge` is a small process of its own, because it is the only one that the internet can reach. Why it is built like this:
[ADR 0060](adr/0060-the-edge-process-and-its-file.md), [ADR 0063](adr/0063-the-password-of-a-site.md),
[ADR 0072](adr/0072-a-group-of-its-own-for-edge.md), [ADR 0073](adr/0073-ten-minutes-after-wrong-passwords-of-a-site.md) [ADR 0074](adr/0074-a-text-that-can-be-read-once.md) and [ADR 0082](adr/0082-reports-about-sites.md).

Without `edge` everything else works. Then leave `STUFFCLOUD_EDGE_DIR` away: nobody can set a password, and the API says so. Without the volume for the marks below, everything but texts that can be read once works, and without that for the reports nobody can report a site.

## What it needs

| | |
|---|---|
| Image | `docker/edge/Dockerfile` |
| User | one of its own, **with a group of its own**. The image has `65531:65531`; `app` is `65532:65532` |
| Group of the file | the directory below belongs to `app` **and to the group of `edge`** (`65532:65531`, mode `0750`), and `app` has that group as an additional one: `group_add: ["65531"]` in Compose, `--group-add 65531` for `docker run`, `SupplementaryGroups=` in systemd. `app` gives the file to the group of the directory. Nothing else of `app` belongs to it, and nobody else should be in it |
| Volume | the directory that `app` writes to as `STUFFCLOUD_EDGE_DIR`, **read-only**, at `/edge`, and in Compose with `volume: {nocopy: true}`: a new volume gets its owner from the image of `app` then, whichever of the two starts first. Nothing else but the next two, least of all the data directory of `app` |
| Volume for the marks | only for texts that can be read once: a directory that belongs to **`edge`** (`65531:65531`, mode `0770`), writable for both, named in `STUFFCLOUD_EDGE_MARKS_DIR` of both. `edge` puts an empty file there for each text that was read, `app` takes it away through the group that it has anyway. **It must outlast a restart like the database: no `tmpfs`, no directory inside a container.** In Compose `edge` has it with `nocopy: true` too |
| Volume for the reports | only when visitors can report a site: another directory like that of the marks (`65531:65531`, mode `0770`, on a disk that outlasts a restart, `nocopy: true`), named in `STUFFCLOUD_EDGE_REPORTS_DIR` of both. `edge` leaves a small file there for each report, `app` takes it over within seconds and deletes it |
| Network | one that it shares with Caddy alone, without a way out (`internal: true` in Docker, as in `compose.dev.yml`). It opens no connection itself. The LAN listener of Caddy should not listen there (`bind` with the address of the other network): otherwise a taken-over `edge` reaches the app through it, like anybody in the LAN |
| Memory | about 20 MB, up to 16 MB more while very many addresses try passwords (calculated, for both listeners), and for each password check the memory of one hash: `STUFFCLOUD_ARGON2_MEMORY_KIB` of **`app`** (19 MiB by default) × `STUFFCLOUD_EDGE_PASSWORD_CHECKS` (2) × 2 listeners |
| Hardening | read-only root file system, `cap_drop: ALL`, `no-new-privileges`, as in `compose.dev.yml` |

Its variables:

| Variable | Default | |
|---|---|---|
| `STUFFCLOUD_EDGE_DIR` | `/edge` in the image | the directory of the file |
| `STUFFCLOUD_EDGE_MARKS_DIR` | unset | the directory of the marks. Without it texts that can be read once answer 503 |
| `STUFFCLOUD_EDGE_REPORTS_DIR` | unset | the directory of the reports. Without it the page to report a site says that this does not work at the moment (503) |
| `STUFFCLOUD_EDGE_LAN_LISTEN` | `0.0.0.0:8001` in the image | for the LAN listener of Caddy |
| `STUFFCLOUD_EDGE_TUNNEL_LISTEN` | unset | for the tunnel listener, another port. Whoever comes in there is from the internet, so never mix the two up |
| `STUFFCLOUD_EDGE_SITE_SCHEME` | `https` | `http` is for the dev stack only |
| `STUFFCLOUD_EDGE_PASSWORD_CHECKS` | `2` | password checks at once, for each listener |

## Setting it up

1. Make a directory (or volume) for the file. It belongs to the user of `app` and the group of `edge`, mode `0750`; a new named volume gets that from the image of `app`. Give `app` that group as an additional one. It must not be the data directory or that of the sites or routes, nor inside or around one of them.
2. Give it to `app`, writable, and name it in `STUFFCLOUD_EDGE_DIR`. **Host commands need the same variable and the same directory**, as with `STUFFCLOUD_ROUTES_DIR`; without it they warn.
3. Start `app`, then `edge`. `app` writes the file at its start, also when no site has a password. `edge` is healthy when it can read it.
4. Hand the addresses of both listeners of `edge` to the imports of `serving.caddy`, and set the options that the head of that file names. **Without `trusted_proxies` and `client_ip_headers` everybody on the internet looks like one
   client**: then nobody is slowed down for guessing, only the pace of each site stays, and `edge` says so in its log once an hour. `docker/caddy/Caddyfile.dev` is an example.
5. Check it: set a password, open the site in a private window, and look at `/readyz` of `app`.

**Without containers** nothing separates the processes by itself. Give `edge` a user and a group of its own. Run as the user of `app`, a taken-over `edge` could read the main database.

## Texts that can be read once

They need one step more. Make the directory (or volume) for the marks, as in the table above, and give it to `app` and `edge`, both with `STUFFCLOUD_EDGE_MARKS_DIR`. A new named volume gets its owner from the image of `app`. It must not be one of the other directories of `app`, nor inside or around one. Host commands
need the variable as well; without it they warn. `GET /api/v1/hosting` says `texts_read_once: true` then, and the owner of a text can set `once`.

- Nobody but `edge` and `app` should write there. Whoever deletes a mark that `app` has not seen yet lets that text be read again; whoever makes one uses a text up.
- The page and its files are deleted about two minutes after somebody read them at the latest, while `app` runs. While it is stopped they stay on the disk, and nobody gets to them. The table in [ADR 0074](adr/0074-a-text-that-can-be-read-once.md) says what is left where and how long. **Your backups and snapshots keep a text as long as you keep them.**
- If you lose the volume while `app` is stopped, texts that were read in that time can be read again. Run `site settle-texts read` before you start Caddy.
- **Give the marks a small file system of their own** if you can (a few MB with enough inodes; a mark is an empty file). `edge` is what the internet reaches, and this and the directory of the reports are the only places where it can write: taken over, it could fill the disk that the directory is on.
- Watch two numbers in `/metrics`, both 0 when all is well: `stuffcloud_read_once_marks_unread` is 1 while `app` cannot look at the marks, so texts that were read keep their content on the disk. `stuffcloud_read_once_texts_unknown` counts texts that nobody gets until you say what they are (below).

## Reports about sites

Every site has a page `/.stuffcloud/report`, and the pages of stuffcloud link to it. Make the directory (or volume) for the reports, as in the table above, and give it to `app` and `edge`, both with `STUFFCLOUD_EDGE_REPORTS_DIR`. It must not be one of the other directories of `app`, nor inside or around one.
Moderators and admins find the reports in the admin area under "Reports", with `GET /api/v1/admin/reports`, or on the host with `stuffcloud-app report list`.

- **Nobody is told about a new report.** Look regularly, or let your monitoring watch `stuffcloud_site_report_cases_open` in `/metrics`: the number of reported sites that wait.
- While `app` is stopped the reports wait in the directory: 20 about one site and 1 000 altogether, and beyond that only the first one about each site, up to 2 000. After that visitors read that their report could not be sent, and `edge` says so in its log.
- `stuffcloud_site_reports_stuck` is 1 while `app` cannot read the directory or a file in it, cannot delete one, or has no place for one. The log says which.
- `app` deletes files with the name of a report, and leaves others alone. They take the place of reports, so put nothing else there.
- A small file system of its own (16 MB are enough) keeps a taken-over `edge` from filling another disk.
- A handled report is deleted after 183 days, or earlier when there are more than 5 000 handled ones. When 20 000 open ones wait, new ones stay in the directory until somebody handles some. No address of a visitor is stored anywhere.

### Dealing with them

Whoever offers sites to the public has to answer reports. What that means depends on your law; stuffcloud brings the tools ([ADR 0084](adr/0084-moderation-and-blocklist.md)):

1. **Name a contact.** Set the address for reports of misuse on the page "Legal" of the admin area (settings group `legal`). It is on `/imprint`. The page of a site to report it needs no address. The contact is also the only way for people who cannot log in: somebody whose account is disabled, and whoever made a site without an account.
2. **Say how fast you are, and keep to it.** A usual promise is to look at a report within 24 hours, and at once for phishing and malware: a phishing page does most of its harm in its first hours, and lists of dangerous sites can put your whole domain on them. Write the time on your imprint or in your rules. Two people who look are better than one on holiday.
3. **Look.** Nothing sends a mail. Let your monitoring tell you when `stuffcloud_site_report_cases_open` is not 0.
4. **Decide.** To take a site down takes two clicks and holds until a moderator releases it. Its files go on the list of blocked content, so nobody publishes them again. Write the owner a sentence: they see it next to the site and can answer once with an appeal ("Blocked sites", "Only sites with an appeal").
5. **Note what came by mail** in the note on an appeal of the block, and what you decided. Only moderators see it.

Give people who only do this the role moderator: they see reports, blocked sites and the blocklist, and login names, but no addresses for mail and no settings.
On the host `stuffcloud-app report ...`, `site-block ...` and `blocklist ...` do the same.

## Texts that nobody knows about

`app` recognises its file for `edge`. When that is missing, damaged or from another time, the database may be an older copy, which does not know which texts were read since. Then `app` shows no unread text to anybody and deletes nothing. The log says how many there are, and again at each start. Say what they are, on the host:

| What happened | Command |
|---|---|
| an older database was put back | `stuffcloud-app site settle-texts read`: **all** unread texts count as read, also those stored since then, and their content is deleted. Their owners see that and store them again |
| nothing was put back: the file was lost, the volume was forgotten in an update, or the server moved | `stuffcloud-app site settle-texts unread`: they can be read once, as before |

With `--dry-run` both only say how many there are. `unread` opens all texts that are closed, also those of an earlier incident that you never decided: if a database was put back at any time since your last decision, take `read`. **When you are not sure, take `read`** too: after `unread` somebody could see a text a second time. Until you decide, visitors see that the text is locked at the moment and that they should ask the person who sent it (status 423), and the owner still has the content.

## Moving to another server

Stop `app`, `edge` and Caddy, and take the directories of `STUFFCLOUD_EDGE_DIR` and `STUFFCLOUD_EDGE_MARKS_DIR` along with the data directory, the sites and the routes, with their owners and modes. Then nothing changes for anybody. The file holds keys and hashes of passwords, so copy it like the database.
Reports that `app` has not taken over yet are in the directory of `STUFFCLOUD_EDGE_REPORTS_DIR`; take it along too.
Without the directory of the file all visitors have to give their password again, and the unread texts are closed until you run `site settle-texts unread`. **Without the marks, texts that were read since `app` last ran count as unread**: start and stop the old `app` once more after `edge` is stopped, so it has seen them all.

## Updating

Update `app` first, then `edge`. When a version changes the format of the file, `edge` answers 503 for all sites with a password and all texts that can be read once until both are updated, whichever comes first, and it opens nothing and uses no text up. After that visitors give the password of a site
again. Texts stay what they were: unread, read or locked. The same holds for the way back to an older version. The page for locked texts brought the last new format.

## Updating: `edge` gets a group of its own

Until #104 `edge` ran with the group of `app` (`65531:65532`). Who sets it up now has nothing to do here. An instance that already has `edge` needs this once, **with `app`, `edge` and Caddy updated together** (Caddy: the `serving.caddy` of the same version):

1. Stop `edge`, then `app`. Sites with a password answer 502 until the end. All others are served.
2. Give the directory to the new group, as root on the host: `chgrp 65531 <directory>`. For a named volume, with any image that has `chgrp`:

   ```sh
   docker run --rm --user 0 --network none --volume <the volume>:/edge <an image with a shell> chgrp 65531 /edge
   ```

3. Give the service `app` the line `group_add: ["65531"]`, and `edge` `user: "65531:65531"`. Host commands that run in a container of their own need the group too; `docker compose exec` has it from the service.
4. Start the new `app`, then `edge` and Caddy. `app` gives the file to the group with its first look. The keys stay, so nobody has to give a password again.
5. Look at the log: neither of the two names a group any more, and `edge` is healthy.

Instead of step 2 you can delete a named volume: a new one gets the group from the image of the new `app`. Then all visitors have to give their password again. Deleting only the file is not enough, because the group is that of the directory.

**If you only update the images and do none of this, everything runs on as before**, with `user: "65531:65532"` in your file: `edge` still has the group of `app`. Only a warning of `app` at its start tells you.

If you do some of the steps and not all, nothing opens:

| What is missing | What happens |
|---|---|
| step 2 | `edge` cannot read the file: sites with a password answer 503, and its log names the group that the directory has. `app` warns at its start that the directory belongs to its own group |
| the group for `app` | `app` cannot give the file away and says so in its log every minute. `edge` cannot read it, and answers 503. `stuffcloud_site_routes_missing` counts all sites with a password |
| `user` of `edge` | it still runs with the group of `app` and cannot read the file: 503 |

With **rootless Docker or `userns-remap`** the numbers in a container are others on the host. Then use the command with `docker run` for a directory too (`--volume <directory>:/edge`), and not `chgrp 65531` on the host.

**A command on the host that is not in the group** (`stuffcloud-app site ...` as a user without it) changes the database, but cannot write the file. If the old file says something that is over, such as an old password, the command deletes it. `app` makes a new one within a minute, with
new keys: all visitors have to give their password again.

## How long somebody waits after wrong passwords

Five wrong passwords for a site are free. Each one after that costs a wait, 1 second first and twice as long each time, **10 minutes at most**. After 15 minutes without a wrong password they are forgotten. Whoever is in already notices nothing: the cookie counts on for its 12 hours.

- **People behind one IPv4 address share this**: an office, or the customers of a mobile provider. One of them can keep the others there out of a site, with sixteen wrong passwords in 17 minutes and then one every 10 minutes. With IPv6 it is the /64, usually one home. Nobody else is affected, and the LAN counts on
  its own. A restart of `edge` forgets all of it.
- **Behind another proxy in front of Caddy the whole LAN can be one address.** Then one person keeps everybody there waiting. Name the proxy in `trusted_proxies`, so Caddy knows the real addresses.
- It slows guessing down and does not stop it: one address has about 1,100 guesses a day for a site, and a /56 of IPv6 about 2,400, because whoever pauses for 15 minutes starts anew. A password has to be good enough for that.
- Addresses of one /56 of IPv6 together have twenty, and wait a minute at most, because some providers give each customer a /64 only.

## When something is wrong

| What | Then |
|---|---|
| `edge` is down | sites with a password answer 502. All others are served |
| `app` is down | nothing changes for visitors |
| the file is missing or broken | sites with a password answer 503 until `app` writes it again: at the next change, within a minute, or at its start. All visitors have to give their password again |
| the log of `edge` says "no permission to read it" | it has not the group of the directory, or the file has another one. The line names both; see "Updating" |
| the volume of the marks is full, missing or not writable for `edge` | texts that can be read once answer 503. They stay unread, but one whose mark was made and could not be brought to the disk is gone, and nobody has seen it. The log of `edge` says why, once a minute at most |
| the log of `app` says that marks stay | it cannot delete them: it is not in the group of the directory, or that has not the mode `0770`. No text can be read again because of that |
| the log of `app` says that nobody knows whether texts were read | see "Texts that nobody knows about" |
| the disk is full | sites with a password stay as they are, new ones are closed. If a password was changed or a site was taken offline, `app` deletes the old file, which closes all of them until there is space |
| `/readyz` says 503, and the log names `edge.sqlite3` | the old file can be neither replaced nor deleted: an old password may still count. Delete it by hand; `app` makes a new one |

Watch `stuffcloud_site_routes_left_open` and `stuffcloud_site_routes_missing` in `/metrics`: both count this file too, and should be 0.

## The keys

Whoever gave the right password gets a cookie for 12 hours, signed with a key that is in this file only. `app` makes a new key every 7 days.

```sh
stuffcloud-app site replace-keys
```

makes new ones at once, so everybody has to give their password again. **It is done only when the command says so.** After an error, or when it was cut off, the old keys may still count: run it again, or start `app`, which does the rest
before it answers its first request. Do this

- after you **restored the whole server** or the volume of this file (below),
- when somebody may have read the file, for example because `edge` was taken over. Then have the passwords changed too: their hashes are in it.

Admins can do the same through the API: `POST /api/v1/admin/pass-keys/replace`.

## Backup and restore

**The file does not belong into a backup.** `app` makes it from the database at its start.

- You restore the **database alone**: `app` notices that the file is from another time and makes new keys. There is nothing to do. **Nobody gets the unread texts that can be read once then**, because the older database does not know which were read since. Run `stuffcloud-app site settle-texts read`.
- You restore **everything**, database and file together: nothing can notice that. Before Caddy starts, run `stuffcloud-app site replace-keys` and `stuffcloud-app site settle-texts read`. The second lets all unread texts count as read; with `--dry-run` it only says how many there are.

**Deleting the file by hand closes the unread texts** until you say what they are.

**In both cases everything about the sites is as old as the database, and some of that opens them again:**

- a site that got its **first password** after the backup has none,
- a site that was taken offline, deleted or made internal since is online, or public, again, also one that a moderator took down since (`stuffcloud-app site-block list` has those that the backup knows),
- a password that was changed since counts again,
- a text that got `once` only after the backup is open for everybody again, as often as they want, with the words that it had then. `site settle-texts` does not touch it, because the database knows nothing about it.

So look before anybody can get in. Keep Caddy stopped, put the database back, and run `stuffcloud-app site list` on the host. It shows for each site `has_password`, the visibility and the state. Compare that with what you know, or with
the list of the database that you replace, if it can still be read. Give a site its password again with `site set-password <id>`, or take it offline with `site take-down <id>`. Then start `app` and Caddy, and tell the owners
from when the backup is.
