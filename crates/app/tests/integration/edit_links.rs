//! Edit links of texts (#51, ADR 0069): what whoever has one can do, what nobody can, and that a refusal does not say why.

use std::time::Duration;

use axum::http::{Method, Request};
use serde_json::{Value, json};
use stuffcloud_app::hosting::WRITE_PACE;
use stuffcloud_app::text_answers::AnswerLimits;
use stuffcloud_core::session::Role;
use stuffcloud_core::zone::Zone;
use stuffcloud_text::page::POLICY;

use crate::attacks::{NAMES, payloads};
use crate::common::{APP_ORIGIN, Browser, EPOCH, Reply, bearer, csrf_headers};
use crate::hosted::{
    DAY, Fault, GARDEN, Gate, HOUR, Hosted, MEADOW, Piece, Script, When, open_zone, put_zone,
};
use crate::site_texts::{notes, path};
use crate::strict;

/// What a link opens.
pub(crate) const LINKED: &str = "/api/v1/edit-link/text";

pub(crate) fn link_path(site: &str) -> String {
    format!("{site}/text/edit-link")
}

/// The text of [`notes`] as somebody with a link sends it.
pub(crate) fn linked(content: &str) -> Value {
    json!({
        "title": "Notes",
        "files": [{"name": "notes.md", "language": null, "content": content}],
    })
}

fn secret_of(made: &Reply) -> String {
    assert_eq!(made.status, 201, "{}", made.text());
    let link = made.json()["link"].as_str().unwrap().to_owned();
    let secret = link
        .strip_prefix(&format!("{APP_ORIGIN}/edit#text="))
        .unwrap();
    assert_eq!(secret.len(), 64);
    secret.to_owned()
}

pub(crate) fn with_secret(secret: &str) -> Vec<(String, String)> {
    let mut headers = csrf_headers();
    headers.push(("authorization".to_owned(), format!("EditLink {secret}")));
    headers
}

impl Hosted {
    /// Makes the edit link of the site, and returns its secret.
    pub(crate) async fn link(&self, site: &str) -> String {
        let made = self
            .ask(&self.alice, Method::POST, &link_path(site), None)
            .await;
        secret_of(&made)
    }

    pub(crate) async fn read_with(&self, secret: &str) -> Reply {
        self.app
            .call(Method::GET, LINKED, &with_secret(secret), None)
            .await
    }

    /// Changes the text as it is now.
    pub(crate) async fn change_with(&self, secret: &str, text: &Value) -> Reply {
        let etag = self.read_with(secret).await;
        let etag = etag.header("etag").unwrap_or("\"none\"").to_owned();
        self.change_if(secret, LINKED, Some(&etag), text).await
    }

    async fn change_if(&self, secret: &str, path: &str, etag: Option<&str>, text: &Value) -> Reply {
        let mut headers = with_secret(secret);
        if let Some(etag) = etag {
            headers.push(("if-match".to_owned(), etag.to_owned()));
        }
        self.app.call(Method::PUT, path, &headers, Some(text)).await
    }

    /// Asserts that the secret opens nothing, and returns the answer to compare it.
    pub(crate) async fn refused(&self, secret: &str) -> Value {
        let read = self.read_with(secret).await.problem(401, "unauthenticated");
        let change = self
            .change_if(secret, LINKED, Some("\"some\""), &linked("no"))
            .await;
        assert_eq!(change.problem(401, "unauthenticated"), read);
        read
    }
}

#[tokio::test]
async fn whoever_has_the_link_reads_and_changes_the_text() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let read = hosted.read_with(&secret).await;
    assert_eq!(read.status, 200, "{}", read.text());
    let etag = read.header("etag").unwrap().to_owned();
    assert_eq!(etag, hosted.meta(GARDEN).await["text"]["etag"]);
    // Nothing about the account, the site beyond its address, or what its owner chose.
    assert_eq!(
        read.json(),
        json!({
            "title": "Notes",
            "files": [{"name": "notes.md", "language": null, "content": "one"}],
            "meta": {"address": "garden.example.org", "etag": etag, "pictures_shown": false},
        })
    );
    assert_eq!(read.header("cache-control"), Some("no-store"));

    // What was read can be sent back.
    let mut text = read.json();
    let same = hosted.change_if(&secret, LINKED, Some(&etag), &text).await;
    assert_eq!(
        same.json(),
        json!({"result": "unchanged", "dry_run": false, "etag": etag})
    );
    text["title"] = json!("Plans");
    text["files"] = json!([
        {"name": "notes.md", "content": "two"},
        {"name": "main.rs", "language": "text", "content": "fn main() {}"},
    ]);
    let tried = hosted
        .change_if(
            &secret,
            &format!("{LINKED}?dry_run=true"),
            Some(&etag),
            &text,
        )
        .await;
    assert_eq!(tried.status, 200, "{}", tried.text());
    assert_eq!(tried.json()["dry_run"], true);
    assert_eq!(hosted.first_file(GARDEN).await, "one");
    let changed = hosted.change_if(&secret, LINKED, Some(&etag), &text).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    let new = changed.header("etag").unwrap().to_owned();
    assert_ne!(new, etag);
    assert_eq!(
        changed.json(),
        json!({"result": "updated", "dry_run": false, "etag": new})
    );
    assert_eq!(hosted.meta(GARDEN).await["text"]["etag"], new);
    assert_eq!(hosted.meta(GARDEN).await["text"]["title"], "Plans");
    assert!(hosted.on_disk("garden/index.html").contains("two"));
    // The log says that it came through the link, and to which site.
    let id = hosted.number("SELECT id FROM sites");
    let actors = hosted.actors("site.published");
    assert_eq!(actors[1..], [format!("site:{id}/edit-link")]);
}

#[tokio::test]
async fn a_link_is_shown_once_and_can_be_replaced_and_withdrawn() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let at = link_path(GARDEN);
    let alice = &hosted.alice;
    // Without a text there is nothing to change.
    hosted
        .ask(alice, Method::POST, &at, None)
        .await
        .assert_problem(409, "conflict");
    hosted.text(MEADOW, "one").await;
    let at = link_path(MEADOW);
    let since = || async { hosted.meta(MEADOW).await["text"]["edit_link_since"].clone() };
    assert_eq!(since().await, Value::Null);

    let dry = format!("{at}?dry_run=true");
    let tried = hosted.ask(alice, Method::POST, &dry, None).await;
    assert_eq!(tried.status, 200, "{}", tried.text());
    assert_eq!(tried.json().get("link"), None);
    assert_eq!(tried.json()["dry_run"], true);
    assert_eq!(since().await, Value::Null);

    let made = hosted.ask(alice, Method::POST, &at, None).await;
    let first = secret_of(&made);
    assert_eq!(made.header("cache-control"), Some("no-store"));
    let shown = made.json()["resource"]["meta"]["text"]["edit_link_since"].clone();
    assert!(shown.is_string());
    assert_eq!(since().await, shown);
    // No other answer has it, neither for the owner nor for an admin.
    let id = hosted.number("SELECT site_id FROM site_edit_links");
    for (who, path) in [
        (alice, MEADOW.to_owned()),
        (alice, path(MEADOW)),
        (alice, "/api/v1/sites".to_owned()),
        (&hosted.root, format!("/api/v1/admin/sites/{id}")),
        (&hosted.root, "/api/v1/admin/audit".to_owned()),
    ] {
        let reply = hosted.ask(who, Method::GET, &path, None).await;
        assert_eq!(reply.status, 200, "{path}");
        assert!(!reply.text().contains(&first), "{path}");
    }
    assert_eq!(hosted.read_with(&first).await.status, 200);

    // Somebody else has no such site.
    for method in [Method::POST, Method::DELETE] {
        hosted
            .ask(&hosted.bob, method, &at, None)
            .await
            .assert_problem(404, "not-found");
    }
    // A condition is about the site.
    let mut headers = alice.write_headers();
    headers.push(("if-match".to_owned(), "\"old\"".to_owned()));
    for method in [Method::POST, Method::DELETE] {
        hosted
            .app
            .call(method, &at, &headers, None)
            .await
            .assert_problem(412, "precondition-failed");
    }
    assert_eq!(hosted.read_with(&first).await.status, 200);

    let second = hosted.link(MEADOW).await;
    assert_ne!(first, second);
    let refused = hosted.refused(&first).await;
    assert_eq!(hosted.read_with(&second).await.status, 200);

    let tried = hosted.ask(alice, Method::DELETE, &dry, None).await;
    assert_eq!(tried.json()["result"], "updated");
    assert_eq!(hosted.read_with(&second).await.status, 200);
    for result in ["updated", "unchanged"] {
        let gone = hosted.ask(alice, Method::DELETE, &at, None).await;
        assert_eq!(gone.status, 200, "{}", gone.text());
        assert_eq!(gone.json()["result"], result);
        assert_eq!(hosted.refused(&second).await, refused);
    }
    assert_eq!(since().await, Value::Null);
    // The owner has it as before.
    assert_eq!(hosted.first_file(MEADOW).await, "one");
    assert_eq!(hosted.actors("site.edit_link_set").len(), 2);
    assert_eq!(hosted.actors("site.edit_link_removed").len(), 1);
}

/// One answer for all of them: it tells nobody whether there is or was such a text.
#[tokio::test]
async fn no_refusal_says_why() {
    let mut hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let refused = hosted.refused(&"0".repeat(64)).await;
    for wrong in ["", "short", &secret.to_uppercase(), &secret.repeat(2)] {
        assert_eq!(hosted.refused(wrong).await, refused, "{wrong}");
    }
    let zone = |zone: Zone| put_zone(&hosted.app, "example.org", &zone);
    // Each is undone, and the link works again: nobody has to give out a new one.
    zone(Zone {
        enabled: false,
        ..open_zone()
    });
    assert_eq!(hosted.refused(&secret).await, refused);
    zone(open_zone());
    assert_eq!(hosted.read_with(&secret).await.status, 200);

    let down = format!("{GARDEN}/take-down");
    assert_eq!(hosted.post(&down, None).await.status, 200);
    assert_eq!(hosted.refused(&secret).await, refused);
    let up = format!("{GARDEN}/put-up");
    assert_eq!(hosted.post(&up, None).await.status, 200);
    assert_eq!(hosted.read_with(&secret).await.status, 200);

    hosted.tamper("UPDATE users SET disabled_at = 1 WHERE login = 'alice'");
    assert_eq!(hosted.refused(&secret).await, refused);
    hosted.tamper("UPDATE users SET disabled_at = NULL WHERE login = 'alice'");
    assert_eq!(hosted.read_with(&secret).await.status, 200);

    // A site of nobody: nobody's limits would count (#54).
    hosted.tamper("UPDATE sites SET owner_id = NULL");
    assert_eq!(hosted.refused(&secret).await, refused);
    hosted.tamper("UPDATE sites SET owner_id = (SELECT id FROM users WHERE login = 'alice')");

    // Its end counts before anybody has noted it, and a change does not put it off.
    let ends = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{GARDEN}/lifetime"),
            Some(json!({"lifetime": "1d"})),
        )
        .await;
    assert_eq!(ends.status, 200, "{}", ends.text());
    let end = hosted.number("SELECT expires_at FROM sites");
    hosted.app.clock.advance(HOUR);
    let changed = hosted.change_with(&secret, &linked("two")).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(hosted.number("SELECT expires_at FROM sites"), end);
    hosted.app.clock.advance(DAY - HOUR);
    assert_eq!(hosted.refused(&secret).await, refused);
    assert_eq!(hosted.first_file_on_disk(), "two");

    hosted.logins_again();
    let gone = hosted
        .ask(&hosted.alice, Method::DELETE, GARDEN, None)
        .await;
    assert_eq!(gone.status, 200, "{}", gone.text());
    assert_eq!(hosted.refused(&secret).await, refused);
    assert_eq!(hosted.number("SELECT COUNT(*) FROM site_edit_links"), 0);
}

impl Hosted {
    fn first_file_on_disk(&self) -> String {
        self.on_disk("garden/raw/notes.md.txt")
    }
}

/// The link stands for the text and for nobody, whoever's cookies come along.
#[tokio::test]
async fn a_link_opens_nothing_else() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let mut both = hosted.alice.write_headers();
    both.push(("authorization".to_owned(), format!("EditLink {secret}")));
    let site = |rest: &str| format!("{GARDEN}{rest}");
    let id = hosted.number("SELECT id FROM sites");
    for (method, path, body) in [
        (Method::GET, "/api/v1/sites".to_owned(), None),
        (Method::GET, site(""), None),
        (Method::PUT, site(""), Some(json!({"visibility": "public"}))),
        (Method::DELETE, site(""), None),
        (Method::GET, site("/text"), None),
        (Method::PUT, site("/text"), Some(notes("no"))),
        (Method::POST, site("/text/edit-link"), None),
        (Method::DELETE, site("/text/edit-link"), None),
        (
            Method::PUT,
            site("/lifetime"),
            Some(json!({"lifetime": "1d"})),
        ),
        (
            Method::PUT,
            site("/password"),
            Some(json!({"password": "tomatoes in may"})),
        ),
        (Method::POST, site("/take-down"), None),
        (Method::POST, site("/versions"), None),
        (Method::GET, "/api/v1/account".to_owned(), None),
        (Method::DELETE, "/api/v1/account".to_owned(), None),
        (Method::DELETE, format!("/api/v1/admin/sites/{id}"), None),
        (Method::DELETE, "/api/v1/auth/sessions".to_owned(), None),
    ] {
        for headers in [&both, &with_secret(&secret)] {
            let reply = hosted
                .app
                .call(method.clone(), &path, headers, body.as_ref())
                .await;
            assert_eq!(reply.status, 401, "{method} {path}: {}", reply.text());
        }
    }
    assert_eq!(hosted.first_file(GARDEN).await, "one");
    // The other way round the account of the owner does not open the routes of links either.
    let own = hosted.ask(&hosted.alice, Method::GET, LINKED, None).await;
    let said = own.problem(401, "unauthenticated");
    assert!(
        said["detail"]
            .as_str()
            .unwrap()
            .contains("the edit link of a text")
    );
    // Nor is the secret a token.
    let bearer = vec![("authorization".to_owned(), format!("Bearer {secret}"))];
    let reply = hosted.app.call(Method::GET, LINKED, &bearer, None).await;
    assert_eq!(reply.status, 401);
}

/// Only a Bearer token is free of the CSRF check. The refusal comes first, so it says nothing about the link.
#[tokio::test]
async fn a_change_through_a_link_passes_the_check_of_browsers() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let etag = hosted.read_with(&secret).await;
    let etag = etag.header("etag").unwrap().to_owned();
    for secret in [secret.as_str(), &"0".repeat(64)] {
        for (name, value) in [
            ("origin", Some("https://evil.example")),
            ("origin", Some("null")),
            ("x-csrf-token", None),
            ("x-csrf-token", Some("0000")),
            ("cookie", None),
        ] {
            let mut headers = with_secret(secret);
            headers.retain(|(header, _)| header != name);
            headers.push(("if-match".to_owned(), etag.clone()));
            if let Some(value) = value {
                headers.push((name.to_owned(), value.to_owned()));
            }
            let reply = hosted
                .app
                .call(Method::PUT, LINKED, &headers, Some(&linked("no")))
                .await;
            assert_eq!(reply.status, 403, "{name} {value:?}: {}", reply.text());
        }
    }
    assert_eq!(hosted.first_file(GARDEN).await, "one");
    // With a session of somebody who is logged in it is the change of the link all the same.
    let mut headers = hosted.bob.write_headers();
    headers.push(("authorization".to_owned(), format!("EditLink {secret}")));
    headers.push(("if-match".to_owned(), etag));
    let reply = hosted
        .app
        .call(Method::PUT, LINKED, &headers, Some(&linked("two")))
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert!(hosted.actors("site.published")[1].ends_with("/edit-link"));
}

/// Several people are at the text, so nobody replaces what they have not seen.
#[tokio::test]
async fn a_change_has_to_name_what_it_changes() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let old = hosted.read_with(&secret).await;
    let old = old.header("etag").unwrap().to_owned();
    for none in [None, Some("*")] {
        hosted
            .change_if(&secret, LINKED, none, &linked("two"))
            .await
            .assert_problem(428, "precondition-required");
    }
    // The owner was faster.
    assert_eq!(hosted.put_text(GARDEN, &notes("owner")).await.status, 200);
    hosted
        .change_if(&secret, LINKED, Some(&old), &linked("two"))
        .await
        .assert_problem(412, "precondition-failed");
    assert_eq!(hosted.first_file(GARDEN).await, "owner");
    assert_eq!(
        hosted.change_with(&secret, &linked("two")).await.status,
        200
    );
}

#[tokio::test]
async fn what_the_owner_decides_is_not_for_a_link() {
    let hosted = Hosted::new().await;
    let picture = "![tree](https://pictures.example/tree.png)";
    hosted.text(GARDEN, picture).await;
    let secret = hosted.link(GARDEN).await;
    let etag = hosted.read_with(&secret).await;
    let etag = etag.header("etag").unwrap().to_owned();
    let mut text = linked(picture);
    text["pictures"] = json!(true);
    let reply = hosted.change_if(&secret, LINKED, Some(&etag), &text).await;
    reply.assert_problem(422, "validation-failed");
    assert!(reply.text().contains("pictures"), "{}", reply.text());
    for query in ["lifetime=1d", "visibility=public", "nothing=1"] {
        hosted
            .change_if(
                &secret,
                &format!("{LINKED}?{query}"),
                Some(&etag),
                &linked("two"),
            )
            .await
            .assert_problem(400, "bad-request");
    }
    // The choice of the owner stays, whatever somebody else writes.
    for choice in [true, false] {
        let mut mine = notes(picture);
        mine["pictures"] = json!(choice);
        assert_eq!(hosted.put_text(GARDEN, &mine).await.status, 200);
        let content = format!("{picture} {choice}");
        let changed = hosted.change_with(&secret, &linked(&content)).await;
        assert_eq!(changed.json()["result"], "updated");
        let now = hosted.get(&path(GARDEN)).await.json();
        assert_eq!(now["pictures"], choice);
        assert_eq!(now["files"][0]["content"], content);
        let page = hosted.on_disk("garden/index.html");
        assert_eq!(page.contains("<img "), choice);
        let read = hosted.read_with(&secret).await.json();
        assert_eq!(read["meta"]["pictures_shown"], choice);
    }
    // The settings of the admin hold as for the owner.
    let large = json!({"max_files": 1, "file_kilobytes": 1, "text_kilobytes": 1, "pictures": true});
    hosted.admin_sets(Some(large)).await;
    let mut two = linked("a");
    two["files"] = json!([{"name": "a", "content": ""}, {"name": "b", "content": ""}]);
    for text in [linked(&"x".repeat(1025)), two] {
        let reply = hosted.change_with(&secret, &text).await;
        assert_eq!(reply.status, 422, "{}", reply.text());
    }
}

/// The limits of the owner hold. Whoever has the link learns that there is no room, and nothing else about the account.
#[tokio::test]
async fn the_limits_of_the_owner_hold_and_stay_private() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    for (column, most) in [("site_files", 1), ("storage_megabytes", 0)] {
        hosted.tamper(&format!(
            "DELETE FROM account_limits;
             INSERT INTO account_limits (user_id, {column}, updated_at) SELECT id, {most}, 1 FROM users WHERE login = 'alice'"
        ));
        let reply = hosted.change_with(&secret, &linked("a longer one")).await;
        let problem = reply.problem(409, "limit-reached");
        assert_eq!(
            problem["detail"],
            "the site of the text has no room for this much. Whoever gave you the edit link can change that"
        );
    }
    hosted.tamper("DELETE FROM account_limits");
    // The owner may not host there any more.
    put_zone(
        &hosted.app,
        "example.org",
        &Zone {
            hosting_roles: vec![Role::Admin],
            ..open_zone()
        },
    );
    let reply = hosted.change_with(&secret, &linked("two")).await;
    let problem = reply.problem(403, "forbidden");
    assert_eq!(
        problem["detail"],
        "the text cannot be changed at the moment. Whoever gave you the edit link can change that"
    );
    assert_eq!(hosted.read_with(&secret).await.status, 200);
    assert_eq!(hosted.first_file(GARDEN).await, "one");
}

/// Whoever has a link of somebody cannot keep them from their own sites, or others with a link of another account.
#[tokio::test]
async fn the_links_of_an_account_have_a_pace_and_places_of_their_own() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    // Every request counts, whatever becomes of it.
    for _ in 0..WRITE_PACE.burst {
        hosted
            .change_if(&secret, LINKED, None, &linked("no"))
            .await
            .assert_problem(428, "precondition-required");
    }
    let refused = hosted.change_with(&secret, &linked("no")).await;
    refused.assert_problem(429, "too-many-requests");
    assert!(refused.header("retry-after").is_some());
    assert_eq!(hosted.read_with(&secret).await.status, 200);
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
    hosted.app.clock.advance(WRITE_PACE.interval_ms);
    assert_eq!(
        hosted.change_with(&secret, &linked("yes")).await.status,
        200
    );

    // The two places of the links are taken, and the owner has two more.
    hosted.app.clock.advance(5 * WRITE_PACE.interval_ms);
    let etag = hosted.read_with(&secret).await;
    let etag = etag.header("etag").unwrap().to_owned();
    let gate = hosted.store.hold("create", When::Before);
    let text = linked("slow");
    let slow = hosted.change_if(&secret, LINKED, Some(&etag), &text);
    let meanwhile = async {
        gate.arrived().await;
        // The server reads a body only when it has a place for it.
        let body = Gate::new();
        let mut request = Request::put(LINKED)
            .header("content-type", "application/json")
            .header("if-match", etag.as_str());
        for (name, value) in with_secret(&secret) {
            request = request.header(name, value);
        }
        let pieces = [
            Piece::Data(br#"{"title": "", "files": "#),
            Piece::Held(body.clone()),
            Piece::Data(br#"[{"name": "a", "content": ""}]}"#),
        ];
        let second = hosted.app.send(request.body(Script::body(pieces)).unwrap());
        let third = async {
            body.arrived().await;
            let third = hosted.change_if(&secret, LINKED, Some(&etag), &text).await;
            third.assert_problem(429, "too-many-requests");
            assert!(
                third.text().contains("of the edit links of the same owner"),
                "{}",
                third.text()
            );
            // The account itself is not refused: `create` checks the answer.
            hosted.create(MEADOW).await;
            gate.open();
            body.open();
        };
        tokio::join!(second, third).0
    };
    let (first, second) = tokio::join!(slow, meanwhile);
    assert_eq!(first.status, 200, "{}", first.text());
    assert_eq!(second.status, 412, "{}", second.text());
}

/// Once the answer to the withdrawal is out, no change through the link begins, also when its body and its files are there. One that is being
/// published by then is another case, see below.
#[tokio::test]
async fn a_change_on_its_way_ends_with_its_link() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    for (operation, ends) in [
        ("create", format!("DELETE {}", link_path(GARDEN))),
        ("put", format!("DELETE {}", link_path(GARDEN))),
        ("put", format!("POST {}", link_path(GARDEN))),
        ("put", format!("POST {GARDEN}/take-down")),
    ] {
        let up = hosted.post(&format!("{GARDEN}/put-up"), None).await;
        assert!(up.status == 200 || up.status == 409, "{}", up.text());
        let secret = hosted.link(GARDEN).await;
        let refused = hosted.read_with(&"0".repeat(64)).await.json();
        let etag = hosted.read_with(&secret).await;
        let etag = etag.header("etag").unwrap().to_owned();
        let gate = hosted.store.hold(operation, When::Before);
        let text = linked("too late");
        let change = hosted.change_if(&secret, LINKED, Some(&etag), &text);
        let end = async {
            gate.arrived().await;
            let (method, path) = ends.split_once(' ').unwrap();
            let method = Method::from_bytes(method.as_bytes()).unwrap();
            let reply = hosted.ask(&hosted.alice, method, path, None).await;
            assert!(reply.status.is_success(), "{ends}: {}", reply.text());
            gate.open();
        };
        let (reply, ()) = tokio::join!(change, end);
        assert_eq!(reply.problem(401, "unauthenticated"), refused, "{ends}");
        assert_eq!(hosted.first_file(GARDEN).await, "one", "{ends}");
        assert_eq!(hosted.first_file_on_disk(), "one", "{ends}");
    }
    assert_eq!(hosted.actors("site.published").len(), 1);
}

/// The app finishes every publish by itself (ADR 0049). So a change that is being published when its link ends still appears. The answer to the
/// owner has that version, and it does not wait for it.
#[tokio::test]
async fn a_change_that_is_being_published_outlives_its_link() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    for method in [Method::DELETE, Method::POST] {
        let secret = hosted.link(GARDEN).await;
        let etag = hosted.read_with(&secret).await;
        let etag = etag.header("etag").unwrap().to_owned();
        let gate = hosted.store.hold("publish", When::Before);
        let text = linked(&format!("just before {method}"));
        let change = hosted.change_if(&secret, LINKED, Some(&etag), &text);
        let end = async {
            gate.arrived().await;
            let reply = hosted
                .ask(&hosted.alice, method.clone(), &link_path(GARDEN), None)
                .await;
            assert!(reply.status.is_success(), "{method}: {}", reply.text());
            let version = reply.json()["resource"]["meta"]["version"].clone();
            assert_eq!(version["state"], "publishing", "{method}");
            let _refused = hosted.refused(&secret).await;
            gate.open();
        };
        let (reply, ()) = tokio::join!(change, end);
        assert_eq!(reply.status, 200, "{method}: {}", reply.text());
        let now = format!("just before {method}");
        assert_eq!(hosted.first_file(GARDEN).await, now);
        assert_eq!(hosted.first_file_on_disk(), now);
        let _refused = hosted.refused(&secret).await;
    }
    // Nothing is on its way any more, and the answer says that too.
    let reply = hosted
        .ask(&hosted.alice, Method::DELETE, &link_path(GARDEN), None)
        .await;
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_ne!(
        reply.json()["resource"]["meta"]["version"]["state"],
        "publishing"
    );
}

/// The finding: every change through the link makes another version of the site. An owner who has to name the one that they have seen never gets
/// to end the link of somebody who goes on changing the text.
#[tokio::test]
async fn whoever_goes_on_changing_the_text_does_not_hold_up_the_end_of_the_link() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    for method in [Method::POST, Method::DELETE] {
        let secret = hosted.link(GARDEN).await;
        let seen = hosted.meta(GARDEN).await["etag"]
            .as_str()
            .unwrap()
            .to_owned();
        // The tag of a site is about when it was changed.
        hosted.app.clock.advance(1);
        let text = linked(&format!("before {method}"));
        assert_eq!(hosted.change_with(&secret, &text).await.status, 200);
        let mut headers = hosted.alice.write_headers();
        headers.push(("if-match".to_owned(), seen));
        hosted
            .app
            .call(method.clone(), &link_path(GARDEN), &headers, None)
            .await
            .assert_problem(412, "precondition-failed");
        assert_eq!(hosted.read_with(&secret).await.status, 200);
        let reply = hosted
            .ask(&hosted.alice, method.clone(), &link_path(GARDEN), None)
            .await;
        assert!(reply.status.is_success(), "{method}: {}", reply.text());
        let _refused = hosted.refused(&secret).await;
    }
}

/// A change of a version that is gone costs nothing: neither is its body read, nor does it wait for the site.
#[tokio::test]
async fn a_change_of_an_old_version_is_refused_at_once() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let old = hosted.read_with(&secret).await;
    let old = old.header("etag").unwrap().to_owned();
    assert_eq!(hosted.put_text(GARDEN, &notes("two")).await.status, 200);
    // The owner is at it again, and has the site for themselves until the gate opens.
    let gate = hosted.store.hold("create", When::Before);
    let three = notes("three");
    let owner = hosted.put_text(GARDEN, &three);
    let meanwhile = async {
        gate.arrived().await;
        let body = Gate::new();
        let mut request = Request::put(LINKED)
            .header("content-type", "application/json")
            .header("if-match", old.as_str());
        for (name, value) in with_secret(&secret) {
            request = request.header(name, value);
        }
        // The rest of the body never comes.
        let pieces = [Piece::Data(br#"{"title": "#), Piece::Held(body)];
        let request = request.body(Script::body(pieces)).unwrap();
        let reply = hosted.app.send(request).await;
        reply.assert_problem(412, "precondition-failed");
        gate.open();
    };
    let (reply, ()) = tokio::join!(owner, meanwhile);
    assert_eq!(reply.status, 200, "{}", reply.text());
    assert_eq!(hosted.first_file(GARDEN).await, "three");
}

/// The tag is looked at again when the body is here: a text that is not based on the current one is not even read. This one is no text at all, and
/// the answer would be another one if the server had looked at it.
#[tokio::test]
async fn a_change_that_became_old_on_its_way_is_not_read() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    for (now, status) in [("one", 422), ("two", 412)] {
        let etag = hosted.read_with(&secret).await;
        let etag = etag.header("etag").unwrap().to_owned();
        let body = Gate::new();
        let mut request = Request::put(LINKED)
            .header("content-type", "application/json")
            .header("if-match", etag);
        for (name, value) in with_secret(&secret) {
            request = request.header(name, value);
        }
        let pieces = [
            Piece::Data(br#"{"title": "", "#),
            Piece::Held(body.clone()),
            Piece::Data(br#""files": []}"#),
        ];
        let change = hosted.app.send(request.body(Script::body(pieces)).unwrap());
        let meanwhile = async {
            body.arrived().await;
            assert_eq!(hosted.put_text(GARDEN, &notes(now)).await.status, 200);
            body.open();
        };
        let (reply, ()) = tokio::join!(change, meanwhile);
        assert_eq!(reply.status, status, "{now}: {}", reply.text());
    }
}

/// A service account has no sessions. The link of its text is as good as that of a person, and the rules of the zone hold for it.
#[tokio::test]
async fn the_text_of_a_service_account_can_have_a_link() {
    let hosted = Hosted::new().await;
    let token = hosted
        .app
        .service_token("robot", Role::User, &["sites:read", "sites:write"]);
    let headers = [bearer(&token)];
    let site = json!({"visibility": "public"});
    let text = notes("one");
    for (path, body) in [(GARDEN.to_owned(), &site), (path(GARDEN), &text)] {
        let made = hosted
            .app
            .call(Method::PUT, &path, &headers, Some(body))
            .await;
        assert!(made.status.is_success(), "{path}: {}", made.text());
    }
    let made = hosted
        .app
        .call(Method::POST, &link_path(GARDEN), &headers, None)
        .await;
    let secret = secret_of(&made);
    let changed = hosted.change_with(&secret, &linked("two")).await;
    assert_eq!(changed.status, 200, "{}", changed.text());
    assert_eq!(hosted.first_file_on_disk(), "two");
    put_zone(
        &hosted.app,
        "example.org",
        &Zone {
            hosting_roles: vec![Role::Admin],
            ..open_zone()
        },
    );
    hosted
        .change_with(&secret, &linked("three"))
        .await
        .assert_problem(403, "forbidden");
    assert_eq!(hosted.first_file_on_disk(), "two");
}

/// SPEC 14: every attack that a text can carry, stored through a link: the page is the one that the same text of the owner gets, and has nothing
/// that runs.
#[tokio::test]
async fn no_attack_gets_further_through_a_link() {
    // It reads more in a moment than a person does.
    let hosted = Hosted::with_answers(AnswerLimits {
        reserve: Duration::from_mins(10),
        ..AnswerLimits::default()
    })
    .await;
    hosted.text(GARDEN, "one").await;
    hosted.text(MEADOW, "one").await;
    let secret = hosted.link(GARDEN).await;
    let mut all = payloads("markdown");
    all.extend(payloads("html"));
    let mut texts: Vec<Value> = all
        .iter()
        .map(|payload| {
            json!({
                "title": payload.replace(['\n', '\r', '\t'], " "),
                "files": [
                    {"name": "a.md", "content": payload},
                    {"name": "a.html", "content": payload},
                    {"name": "a", "language": "javascript", "content": payload},
                ],
            })
        })
        .collect();
    let files: Vec<Value> = NAMES
        .iter()
        .map(|name| json!({"name": name, "content": "<script>document.title='attacked'</script>"}))
        .collect();
    texts.push(json!({"title": "", "files": files}));
    let mut stored = 0;
    for text in &texts {
        let through_link = hosted.change_with(&secret, text).await;
        let mut mine = text.clone();
        mine["pictures"] = json!(false);
        mine["once"] = json!(false);
        let own = hosted.put_text(MEADOW, &mine).await;
        assert_eq!(through_link.status, own.status, "{text}: {}", own.text());
        if own.status != 200 {
            // Not a title or a name that a text can have, whoever sends it.
            assert_eq!(own.status, 422, "{}", own.text());
            continue;
        }
        stored += 1;
        let page = hosted.on_disk("garden/index.html");
        assert_eq!(page, hosted.on_disk("meadow/index.html"));
        let read = strict::read(&page).unwrap_or_else(|error| panic!("{error}: {text}"));
        assert_eq!(read.policy, POLICY);
        // The answers are data: JSON that no browser takes for a page.
        let back = hosted.read_with(&secret).await;
        assert_eq!(back.status, 200, "{}", back.text());
        assert_eq!(back.header("content-type"), Some("application/json"));
        assert_eq!(back.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(
            back.json()["title"],
            hosted.meta(GARDEN).await["text"]["title"]
        );
        assert_eq!(
            back.json()["files"][0]["content"],
            text["files"][0]["content"]
        );
    }
    assert!(stored * 10 > texts.len() * 9, "{stored} of {}", texts.len());
}

/// Neither the secret nor what somebody wrote is in the log of the app, whatever happens.
#[tokio::test]
async fn the_secret_is_in_no_log() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let wrong = "f".repeat(64);
    let _read = hosted.read_with(&secret).await;
    let _changed = hosted
        .change_with(&secret, &linked("my secret plans"))
        .await;
    let _refused = hosted.refused(&wrong).await;
    hosted.store.fail("create", Fault::Broken(When::Before));
    let failed = hosted.change_with(&secret, &linked("three")).await;
    assert_eq!(failed.status, 503, "{}", failed.text());
    let log = hosted.log.text();
    let audit = format!("{:?}", hosted.app.db.audit_log().unwrap());
    for hidden in [&secret, &wrong, "my secret plans"] {
        assert!(!log.contains(hidden) && !audit.contains(hidden));
    }
    // The database has the hash, and the copy of the account says since when.
    let hash = hosted.number("SELECT length(token_hash) FROM site_edit_links");
    assert_eq!(hash, 32);
    assert_eq!(
        hosted.number("SELECT created_at FROM site_edit_links"),
        EPOCH
    );
}

/// With an API token of the owner it works as in the browser.
#[tokio::test]
async fn a_token_makes_and_withdraws_a_link() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let user: &Browser = &hosted.alice;
    let id = user.session.user.id;
    let token = |name: &str, scope: &'static str| {
        let secret = hosted.app.token_for(id, name, &[scope], None);
        vec![bearer(&secret)]
    };
    let at = link_path(GARDEN);
    let reader = token("reader", "sites:read");
    hosted
        .app
        .call(Method::POST, &at, &reader, None)
        .await
        .assert_problem(403, "forbidden");
    let writer = token("writer", "sites:write");
    let made = hosted.app.call(Method::POST, &at, &writer, None).await;
    let secret = secret_of(&made);
    assert_eq!(hosted.read_with(&secret).await.status, 200);
    let gone = hosted.app.call(Method::DELETE, &at, &writer, None).await;
    assert_eq!(gone.status, 200);
    let _refused = hosted.refused(&secret).await;
}

/// A text of bob with a link. Its secret.
async fn link_of_bob(hosted: &Hosted) -> String {
    let site = json!({"visibility": "internal"});
    for (path, body) in [(MEADOW.to_owned(), site), (path(MEADOW), notes("bob"))] {
        let made = hosted
            .ask(&hosted.bob, Method::PUT, &path, Some(body))
            .await;
        assert!(made.status.is_success(), "{path}: {}", made.text());
    }
    let path = link_path(MEADOW);
    secret_of(&hosted.ask(&hosted.bob, Method::POST, &path, None).await)
}

/// The links end only when the person asks for it, and the answer counts them. Those of others are no matter of theirs.
#[tokio::test]
async fn signing_out_everywhere_ends_the_links_when_asked() {
    let mut hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let bobs = link_of_bob(&hosted).await;
    for (query, ended) in [
        ("", 0),
        ("?end_edit_links=false", 0),
        ("?end_edit_links=true", 1),
        ("?end_edit_links=true", 0),
    ] {
        let path = format!("/api/v1/auth/sessions{query}");
        let out = hosted.ask(&hosted.alice, Method::DELETE, &path, None).await;
        assert_eq!(
            out.json(),
            json!({"ended": 1, "revoked_tokens": 0, "ended_edit_links": ended}),
            "{query}"
        );
        hosted.logins_again();
        // Once they are over they stay over.
        let status = hosted.read_with(&secret).await.status;
        let over = query.ends_with("true");
        assert_eq!(status, if over { 401 } else { 200 }, "{query}");
    }
    assert_eq!(hosted.read_with(&bobs).await.status, 200);
    let actor = format!("user:{}/session", hosted.alice.session.user.id);
    assert_eq!(hosted.actors("site.edit_link_removed"), [actor]);
}

/// The same when an admin signs the person out (ADR 0075).
#[tokio::test]
async fn an_admin_who_signs_a_person_out_ends_the_links_when_asked() {
    let mut hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let bobs = link_of_bob(&hosted).await;
    for (query, ended) in [
        ("", 0),
        ("?end_edit_links=false", 0),
        ("?end_edit_links=true", 1),
        ("?end_edit_links=true", 0),
    ] {
        let path = format!("/api/v1/admin/users/alice/sessions{query}");
        let out = hosted.ask(&hosted.root, Method::DELETE, &path, None).await;
        assert_eq!(
            out.json(),
            json!({"ended": 1, "revoked_tokens": 0, "ended_edit_links": ended}),
            "{query}"
        );
        hosted.logins_again();
        let status = hosted.read_with(&secret).await.status;
        let over = query.ends_with("true");
        assert_eq!(status, if over { 401 } else { 200 }, "{query}");
    }
    assert_eq!(hosted.read_with(&bobs).await.status, 200);
    let actor = format!("user:{}/session", hosted.root.session.user.id);
    assert_eq!(hosted.actors("site.edit_link_removed"), [actor]);
}

/// With the link from an admin. The answer says nothing about the edit links in any case.
#[tokio::test]
async fn a_password_reset_ends_the_links_when_asked() {
    let hosted = Hosted::new().await;
    hosted.text(GARDEN, "one").await;
    let secret = hosted.link(GARDEN).await;
    let bobs = link_of_bob(&hosted).await;
    for (choice, status) in [(None, 200), (Some(false), 200), (Some(true), 401)] {
        let link = "/api/v1/admin/users/alice/password-reset";
        let link = hosted.ask(&hosted.root, Method::POST, link, None).await;
        assert_eq!(link.status, 201, "{}", link.text());
        let mut body = json!({"token": link.json()["token"], "password": "short"});
        if let Some(choice) = choice {
            body["end_edit_links"] = json!(choice);
        }
        let reset = "/api/v1/auth/password-reset";
        let headers = csrf_headers();
        let send = |body: Value| {
            let headers = &headers;
            let app = &hosted.app;
            async move { app.call(Method::POST, reset, headers, Some(&body)).await }
        };
        // A reset that is refused ends nothing.
        send(body.clone())
            .await
            .assert_problem(422, "validation-failed");
        assert_eq!(hosted.read_with(&secret).await.status, 200);
        body["password"] = json!("a brand new passphrase");
        let done = send(body).await;
        assert_eq!((done.status.as_u16(), done.text()), (204, String::new()));
        assert_eq!(hosted.read_with(&secret).await.status, status, "{choice:?}");
    }
    assert_eq!(hosted.read_with(&bobs).await.status, 200);
    let actor = format!("user:{}", hosted.alice.session.user.id);
    assert_eq!(hosted.actors("site.edit_link_removed"), [actor]);
}
