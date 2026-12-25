//! What the accounts use, for an admin (#50, ADR 0062): the list with its order and pages, and the room on the disk.

use axum::http::Method;
use serde_json::{Value, json};
use stuffcloud_core::session::{Role, UserKind};

use crate::common::{Browser, Policy, Reply, TestApp, bearer};
use crate::hosted::{Fault, GARDEN, Hosted, When};

const USAGE: &str = "/api/v1/admin/usage";
const DISK: &str = "/api/v1/admin/usage/disk";
/// The reserve of an operator who says nothing.
const RESERVE: u64 = 1_000_000_000;

fn admin(app: &TestApp) -> Browser {
    let user = app
        .db
        .create_user("root", UserKind::Person, Role::Admin, None, 1)
        .unwrap();
    app.session_for(user.id)
}

async fn get(app: &TestApp, browser: &Browser, path: &str) -> Reply {
    app.call(Method::GET, path, &browser.read_headers(), None)
        .await
}

#[tokio::test]
async fn an_admin_sees_who_uses_how_much() {
    let hosted = Hosted::new().await;
    let root = &hosted.root;
    hosted.create(GARDEN).await;
    let _version = hosted.version(GARDEN, b"hello").await;
    let limits = async |login: &str| {
        let path = format!("/api/v1/admin/users/{login}/limits");
        get(&hosted.app, root, &path).await.json()
    };
    let list = get(&hosted.app, root, USAGE).await;
    assert_eq!(list.status, 200, "{}", list.text());
    let accounts = list.json()["accounts"].as_array().unwrap().clone();
    let mut logins = Vec::new();
    for account in &accounts {
        let login = account["meta"]["login"].as_str().unwrap().to_owned();
        // The same document that the limits of the account have, so it can be written there.
        assert_eq!(*account, limits(&login).await);
        logins.push(login);
    }
    // Who has files is first, and the others follow by name.
    assert_eq!(logins.first().unwrap(), "alice");
    assert!(accounts[0]["meta"]["used"]["storage_bytes"].as_u64() > Some(5));
    let mut others = logins.split_off(1);
    assert!(others.contains(&"root".to_owned()));
    let given = others.clone();
    others.sort_unstable();
    assert_eq!(given, others);

    let first = get(&hosted.app, root, &format!("{USAGE}?limit=1"))
        .await
        .json();
    let next = first["next"].as_str().unwrap();
    let used = accounts[0]["meta"]["used"]["storage_bytes"]
        .as_u64()
        .unwrap();
    assert_eq!(next, format!("{used}-alice"));
    let rest = get(&hosted.app, root, &format!("{USAGE}?after={next}"))
        .await
        .json();
    assert_eq!(rest, json!({"accounts": accounts[1..]}));
    for wrong in ["after=alice", "limit=0", "sort=login"] {
        let refused = get(&hosted.app, root, &format!("{USAGE}?{wrong}")).await;
        refused.assert_problem(400, "bad-request");
    }
}

/// Who may ask is the permission for the accounts: an admin, and a token of one that has it.
#[tokio::test]
async fn nobody_but_an_admin_sees_the_usage_of_others() {
    let hosted = Hosted::new().await;
    let app = &hosted.app;
    hosted.create(GARDEN).await;
    let moderator = app.login("maud", Role::Moderator);
    let reader = app.service_token("reader", Role::Admin, &["admin:users:read"]);
    let other = app.service_token("other", Role::Admin, &["account:read", "admin:audit:read"]);
    for path in [USAGE, DISK] {
        app.get(path).await.assert_problem(401, "unauthenticated");
        // Also not the owner of the site: the list has all accounts.
        for browser in [&hosted.alice, &hosted.bob, &moderator] {
            get(app, browser, path)
                .await
                .assert_problem(403, "forbidden");
        }
        let with = async |secret| app.call(Method::GET, path, &[bearer(secret)], None).await;
        with(&other).await.assert_problem(403, "forbidden");
        assert_eq!(with(&reader).await.status, 200);
        assert_eq!(get(app, &hosted.root, path).await.status, 200);
    }
}

/// The page of the owner reads these two routes: each has the own account only, whoever asks.
#[tokio::test]
async fn everybody_sees_the_usage_of_the_own_sites_only() {
    let hosted = Hosted::new().await;
    hosted.create(GARDEN).await;
    let _version = hosted.version(GARDEN, b"hello").await;
    for (browser, sites, uses) in [
        (&hosted.alice, 1, true),
        (&hosted.bob, 0, false),
        (&hosted.root, 0, false),
    ] {
        let limits = get(&hosted.app, browser, "/api/v1/account/limits")
            .await
            .json();
        let used = &limits["used"];
        assert_eq!(used["sites"], sites);
        assert_eq!(used["storage_bytes"].as_u64().unwrap() > 0, uses);
        let list = get(&hosted.app, browser, "/api/v1/sites").await.json();
        assert_eq!(list["sites"].as_array().unwrap().len(), sites);
    }
}

#[tokio::test]
async fn an_admin_sees_the_room_on_the_disk() {
    let hosted = Hosted::new().await;
    let root = &hosted.root;
    let disk = async || get(&hosted.app, root, DISK).await.json();
    let said = |bytes: u64, files: Option<u64>, full: bool| {
        let mut document = json!({"hosting": true, "free_bytes": bytes, "reserve_bytes": RESERVE, "reserve_files": 61_035, "nearly_full": full});
        if let Some(files) = files {
            document["free_files"] = json!(files);
        }
        document
    };
    for (bytes, files, full) in [
        (RESERVE, Some(61_035), false),
        (RESERVE, None, false),
        (RESERVE - 1, Some(61_035), true),
        (RESERVE, Some(61_034), true),
        (0, Some(0), true),
    ] {
        hosted.store.free_space(bytes, files);
        assert_eq!(disk().await, said(bytes, files, full));
    }
    // A disk that does not answer is in the log, and the page says that nobody knows.
    hosted.store.fail("free", Fault::Broken(When::Before));
    assert_eq!(
        disk().await,
        json!({"hosting": true, "reserve_bytes": RESERVE, "reserve_files": 61_035, "nearly_full": false})
    );
    assert_eq!(hosted.logged("asking for the free space"), 1);
}

#[tokio::test]
async fn without_hosting_there_is_no_disk() {
    let app = TestApp::new(Policy::Production);
    let root = admin(&app);
    let disk: Value = get(&app, &root, DISK).await.json();
    assert_eq!(
        disk,
        json!({"hosting": false, "reserve_bytes": RESERVE, "reserve_files": 61_035, "nearly_full": false})
    );
    assert_eq!(get(&app, &root, USAGE).await.status, 200);
}
