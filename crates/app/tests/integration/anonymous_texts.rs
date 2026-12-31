//! Texts without an account (#54, ADR 0085) through the whole app: what whoever has the key of such a site can do with its text, and that it has
//! what every other site without an account has: an end, one limit for all of them, no secret but the key, and nothing from elsewhere.

use std::time::Duration;

use axum::body::Body;
use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_app::resource::rfc3339;
use stuffcloud_app::text_answers::AnswerLimits;

use crate::anonymous_sites::{Visitor, limits, open, settings, zone_for_all};
use crate::common::{EPOCH, Reply};
use crate::hosted::{DAY, GARDEN, Hosted, MEADOW, When, put_zone, send};

const TEXT: &str = "/api/v1/anonymous-site/text";

fn notes(content: &str) -> Value {
    json!({
        "title": "Notes",
        "files": [{"name": "notes.md", "language": null, "content": content}],
    })
}

impl Visitor {
    async fn put_text(&self, hosted: &Hosted, query: &str, text: Value) -> Reply {
        let path = format!("{TEXT}{query}");
        self.ask(&hosted.app, Method::PUT, &path, Some(text)).await
    }

    async fn text(&self, hosted: &Hosted) -> Reply {
        self.ask(&hosted.app, Method::GET, TEXT, None).await
    }
}

fn detail(reply: &Reply, status: u16, slug: &str) -> String {
    let problem = reply.problem(status, slug);
    problem["detail"].as_str().unwrap_or_default().to_owned()
}

#[tokio::test]
async fn a_text_without_an_account_from_its_start_to_its_end() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, name) = visitor.made(app).await;
    // It is no text yet.
    let none = detail(&holder.text(&hosted).await, 404, "not-found");
    assert_eq!(none, "the site is not a text");

    let dry = holder
        .put_text(&hosted, "?dry_run=true", notes("# One"))
        .await;
    assert_eq!(dry.status, 200, "{}", dry.text());
    assert_eq!(dry.json()["dry_run"], true);
    assert_eq!(hosted.routes(), Vec::<String>::new());

    let made = holder
        .put_text(&hosted, "?lifetime=7d", notes("# One"))
        .await;
    assert_eq!(made.status, 201, "{}", made.text());
    let document = made.json();
    let meta = &document["resource"]["meta"];
    assert_eq!(document["resource"]["visibility"], "internal");
    assert_eq!(meta["state"], "published");
    assert_eq!(meta["expires_at"], rfc3339(EPOCH + 7 * DAY).unwrap());
    assert_eq!(document["edit_link_ended"], false);
    assert_eq!(
        hosted.served(),
        [
            format!("example.org/{name}/index.html"),
            format!("example.org/{name}/raw/notes.md.txt")
        ]
    );
    // The headers are those of a site without an account.
    assert_eq!(hosted.routes().len(), 1);
    assert!(hosted.routes()[0].ends_with(".internal-anonymous"));
    let actor = "site:1/key".to_owned();
    assert_eq!(hosted.actors_of_sites("site.published"), [actor]);

    let read = holder.text(&hosted).await;
    assert_eq!(read.status, 200, "{}", read.text());
    let etag = read.header("etag").unwrap().to_owned();
    assert_eq!(made.header("etag"), Some(&*etag));
    let mut expected = notes("# One");
    expected["meta"] = json!({"address": meta["address"], "etag": etag, "pictures_shown": false});
    assert_eq!(read.json(), expected);

    // What was read can be sent back, and nobody undoes the change of somebody else who has the key too.
    let same = holder.put_text(&hosted, "", read.json()).await;
    assert_eq!(same.json()["result"], "unchanged", "{}", same.text());
    let old = holder.with("if-match", "\"0\"");
    let refused = old.put_text(&hosted, "", notes("two")).await;
    let _problem = refused.problem(412, "precondition-failed");
    app.clock.advance(DAY);
    let current = holder.with("if-match", &etag);
    let second = current.put_text(&hosted, "", notes("two")).await;
    assert_eq!(second.status, 200, "{}", second.text());
    let end = rfc3339(EPOCH + 7 * DAY).unwrap();
    assert_eq!(second.json()["resource"]["meta"]["expires_at"], end);

    // It goes offline, stays so with a new version, and is deleted as every other.
    assert_eq!(holder.act(app, "take-down").await.status, 200);
    let third = holder.put_text(&hosted, "", notes("three")).await;
    assert_eq!(third.status, 200, "{}", third.text());
    assert_eq!(hosted.routes(), Vec::<String>::new());
    assert_eq!(
        holder.text(&hosted).await.json()["files"][0]["content"],
        "three"
    );
    let site = "/api/v1/anonymous-site";
    assert_eq!(
        holder.ask(app, Method::DELETE, site, None).await.status,
        200
    );
    let gone = holder.text(&hosted).await;
    let _problem = gone.problem(401, "unauthenticated");
    hosted.keep_store().await;
    assert_eq!(hosted.served(), Vec::<String>::new());
}

/// Nothing that a key can say makes the page load something from elsewhere, makes it last, or gives it another secret.
#[tokio::test]
async fn a_text_with_a_key_has_no_more_than_a_title_and_files() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (holder, name) = visitor.made(app).await;
    for field in ["pictures", "once", "edit_link", "visibility"] {
        let mut text = notes("one");
        text[field] = json!(true);
        let refused = holder.put_text(&hosted, "", text).await;
        let _problem = refused.problem(422, "validation-failed");
    }
    for query in ["?replace_files=true", "?visibility=public"] {
        let refused = holder.put_text(&hosted, query, notes("one")).await;
        let said = detail(&refused, 400, "bad-request");
        assert!(said.starts_with("unknown query parameter"), "{said}");
    }
    for (lifetime, said) in [
        ("permanent", "account"),
        ("2200-01-01T00:00:00Z", "30 days"),
    ] {
        let query = format!("?lifetime={lifetime}");
        let refused = holder.put_text(&hosted, &query, notes("one")).await;
        let problem = refused.problem(422, "validation-failed").to_string();
        assert!(problem.contains(said), "{problem}");
    }
    assert_eq!(hosted.routes(), Vec::<String>::new());

    let picture = "![a](https://pictures.example/a.png) <script>alert(1)</script>";
    let made = holder.put_text(&hosted, "", notes(picture)).await;
    assert_eq!(made.status, 201, "{}", made.text());
    let page = hosted.on_disk(&format!("{name}/index.html"));
    assert!(!page.contains("<img"), "{page}");
    assert!(!page.contains("<script"), "{page}");
    assert!(page.contains("href=\"https://pictures.example/a.png\""));

    // The operator on the host cannot give it a second secret either.
    let step = app.db.set_edit_link(
        1,
        &stuffcloud_db::token_hash(&stuffcloud_core::token::Token::from_bytes([8; 32])),
        stuffcloud_db::Whose::Everybody,
        &stuffcloud_db::WriteContext {
            now: EPOCH,
            actor: None,
            dry_run: false,
        },
    );
    let refused = stuffcloud_core::site_state::Refusal::HasKey;
    assert_eq!(step.unwrap(), stuffcloud_db::SiteStep::Refused(refused));
}

/// A site is a text or has files, and whoever has only a key hears what they can do.
#[tokio::test]
async fn a_text_stays_a_text() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    let (text, _name) = visitor.made(app).await;
    let (files, _name) = visitor.made(app).await;
    assert_eq!(text.put_text(&hosted, "", notes("one")).await.status, 201);
    assert_eq!(files.publish(app, "one").await.status, 200);
    let refused = files.put_text(&hosted, "", notes("one")).await;
    assert_eq!(
        detail(&refused, 409, "conflict"),
        "the site has files and takes no text: make another site for the text"
    );
    let refused = text.act(app, "versions").await;
    assert_eq!(
        detail(&refused, 409, "conflict"),
        "the site is a text and stays one: replace it as a whole at /api/v1/anonymous-site/text, or make another site for the files"
    );
}

/// Its limits are those of the sites without an account, and an account has its own.
#[tokio::test]
async fn texts_count_like_all_sites_without_an_account() {
    let (hosted, visitor) = open().await;
    let app = &hosted.app;
    settings(
        app,
        "anonymous-sites",
        &limits(&json!({"site_files": 2, "site_megabytes": 2, "storage_megabytes": 1})),
    );
    let (holder, _name) = visitor.made(app).await;
    let mut two = notes("one");
    two["files"] = json!([
        {"name": "a.md", "language": null, "content": "a"}, {"name": "b.md", "language": null, "content": "b"},
    ]);
    let refused = holder.put_text(&hosted, "", two).await;
    let _problem = refused.problem(409, "limit-reached");
    let large = "x".repeat(600_000);
    let refused = holder.put_text(&hosted, "", notes(&large)).await;
    let said = detail(&refused, 409, "limit-reached");
    assert!(
        said.starts_with(
            "all sites on this server that were made without an account can take 1000000 bytes together"
        ),
        "{said}"
    );
    assert!(
        said.ends_with("the sites of an account have room of their own"),
        "{said}"
    );
    let owned = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            GARDEN,
            Some(json!({"visibility": "internal"})),
        )
        .await;
    assert_eq!(owned.status, 201);
    let mut text = notes(&large);
    text["pictures"] = json!(false);
    text["once"] = json!(false);
    let own = hosted
        .ask(
            &hosted.alice,
            Method::PUT,
            &format!("{GARDEN}/text"),
            Some(text),
        )
        .await;
    assert_eq!(own.status, 201, "{}", own.text());
}

/// Changes of a text have the pace of all changes with a key.
#[tokio::test]
async fn texts_have_the_pace_of_other_changes() {
    let (hosted, visitor) = open().await;
    let (holder, _name) = visitor.made(&hosted.app).await;
    let mut admitted = 0;
    let refused = loop {
        let reply = holder
            .put_text(&hosted, "?dry_run=true", notes("one"))
            .await;
        if reply.status == 429 {
            break reply;
        }
        assert_eq!(reply.status, 200, "{}", reply.text());
        admitted += 1;
        assert!(admitted < 100);
    };
    assert_eq!(admitted, 60);
    let said = detail(&refused, 429, "too-many-requests");
    assert!(
        said.starts_with("too many changes to sites without an account"),
        "{said}"
    );
}

/// All clients without an account have the places of one account, however many network lines they come from.
#[tokio::test]
async fn strangers_together_leave_the_places_to_the_accounts() {
    let hosted = Hosted::with_answers(AnswerLimits {
        wait: Duration::from_millis(200),
        ..AnswerLimits::default()
    })
    .await;
    put_zone(&hosted.app, "example.org", &zone_for_all());
    let app = &hosted.app;
    let mut holders = Vec::new();
    for from in ["192.168.1.20", "192.168.1.30", "192.168.1.40"] {
        holders.push(Visitor::at(from).made(app).await.0);
    }
    // Two of them are at the store with their texts.
    let mut running = Vec::new();
    for holder in &holders[..2] {
        let gate = hosted.store.hold("create", When::Before);
        let sender = holder.with("content-type", "application/json");
        let body = Body::from(notes(&"\"x\" ".repeat(200_000)).to_string());
        running.push((
            send(&hosted, sender.request(&Method::PUT, TEXT, body)),
            gate,
        ));
        running.last().unwrap().1.arrived().await;
    }
    let refused = holders[2].put_text(&hosted, "", notes("one")).await;
    let said = detail(&refused, 429, "too-many-requests");
    assert_eq!(
        said,
        "2 requests with a text of clients without an account are running, and no more can at once; try again in 5 seconds"
    );
    for (reply, gate) in running {
        gate.open();
        assert_eq!(reply.await.unwrap().status(), 201);
    }
    // One of them takes its answer slowly.
    let reading = holders[0].request(&Method::GET, TEXT, Body::empty());
    let unread = send(&hosted, reading).await.unwrap();
    assert_eq!(unread.status(), 200);
    let said = detail(&holders[1].text(&hosted).await, 429, "too-many-requests");
    assert!(
        said.starts_with("1 answers with a text of clients without an account"),
        "{said}"
    );
    hosted.text(MEADOW, "one").await;
    assert_eq!(hosted.first_file(MEADOW).await, "one");
    drop(unread);
    assert_eq!(holders[1].text(&hosted).await.status, 200);
}
