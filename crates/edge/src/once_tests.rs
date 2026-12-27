//! A text that can be read once (#53, ADR 0074).

use stuffcloud_core::platform_page::{ALREADY_READ, LOCKED, MISSING, READ_ONCE};
use stuffcloud_core::read_once::TEXT_HEADER;
use stuffcloud_edge_db::marks;

use super::*;

const NOTE: &str = "note.example.org";
const FRONT: (&str, &str) = ("GET", FRONT_PATH);
const VIEW: (&str, &str) = ("POST", VIEW_PATH);
const CONFIRMED: &str = "read=once";

fn id(byte: u8) -> ReadId {
    ReadId::from_bytes([byte; 16])
}

/// The file with the text `NOTE`; `password`: it asks for [`RIGHT`] too.
fn with(once: Once, public: bool, password: bool) -> Contents {
    let mut contents = contents(1, vec![key(1)]);
    let hash = contents.sites[0].password.clone();
    contents.sites.push(ProtectedSite {
        host: NOTE.to_owned(),
        public,
        password: hash.filter(|_hash| password),
        once: Some(once),
    });
    contents
}

fn tell(fixture: &Fixture, contents: &Contents) {
    write(fixture.directory.path(), contents).unwrap();
}

fn texts(once: Once) -> Fixture {
    let fixture = fixture();
    tell(&fixture, &with(once, true, false));
    fixture
}

fn marks_of(fixture: &Fixture) -> Vec<ReadId> {
    let mut found = marks::list(&fixture.directory.path().join(MARKS), 100)
        .unwrap()
        .0;
    found.sort();
    found
}

async fn front(service: &Service, host: &str, cookies: &[&str]) -> Got {
    let mut headers = vec![("host", host)];
    headers.extend(cookies.iter().map(|cookie| ("cookie", *cookie)));
    ask(service, NOW, FRONT, &headers, "").await
}

async fn view(service: &Service, host: &str, cookies: &[&str], body: &str) -> Got {
    let origin = format!("https://{host}");
    let mut headers = vec![("host", host), ("origin", &origin), FORM, CLIENT];
    headers.extend(cookies.iter().map(|cookie| ("cookie", *cookie)));
    ask(service, NOW, VIEW, &headers, body).await
}

fn page(status: u16, headers: HeaderSet, page: &stuffcloud_core::platform_page::Page<'_>) -> Got {
    Got {
        status,
        headers: set(headers, &[HTML]),
        body: page.html(),
    }
}

fn asks() -> Got {
    page(200, HeaderSet::PageForm, &READ_ONCE)
}

fn is_read() -> Got {
    page(410, HeaderSet::Page, &ALREADY_READ)
}

fn is_locked() -> Got {
    page(423, HeaderSet::Page, &LOCKED)
}

fn yes(id: ReadId) -> Got {
    Got {
        status: 200,
        headers: set(HeaderSet::Page, &[(TEXT_HEADER, &id.name())]),
        body: String::new(),
    }
}

/// The acceptance criterion of #53: only the form reads it, and only once.
#[tokio::test]
async fn looking_reads_nothing_and_the_first_form_reads_it() {
    let fixture = texts(Once::Unread(id(7)));
    for service in [&fixture.lan, &fixture.internet] {
        for _ in 0..3 {
            assert_eq!(front(service, NOTE, &[]).await, asks());
            let head = ask(service, NOW, ("HEAD", FRONT_PATH), &[("host", NOTE)], "").await;
            assert_eq!(head, asks(), "the server leaves the body of it out");
            for method in ["GET", "HEAD", "PUT", "OPTIONS"] {
                let headers = [("host", NOTE), ("origin", "https://note.example.org"), FORM];
                let got = ask(service, NOW, (method, VIEW_PATH), &headers, CONFIRMED).await;
                assert_eq!(got.status, 404, "{method}");
            }
        }
    }
    assert_eq!(marks_of(&fixture), []);
    assert_eq!(
        view(&fixture.internet, NOTE, &[], CONFIRMED).await,
        yes(id(7))
    );
    assert_eq!(marks_of(&fixture), [id(7)]);
    for service in [&fixture.lan, &fixture.internet] {
        assert_eq!(view(service, NOTE, &[], CONFIRMED).await, is_read());
        assert_eq!(front(service, NOTE, &[]).await, is_read());
    }
    // `app` was stopped so far. It knows now, and takes the mark away.
    tell(&fixture, &with(Once::Read, true, false));
    marks::remove(&fixture.directory.path().join(MARKS), id(7)).unwrap();
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, is_read());
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, is_read());
    assert_eq!(marks_of(&fixture), []);
}

/// Nobody knows whether somebody has read it: it says so, whatever is asked, and notes nothing.
#[tokio::test]
async fn a_text_that_nobody_knows_about_is_locked_and_gets_no_mark() {
    let fixture = texts(Once::Unknown);
    for service in [&fixture.lan, &fixture.internet] {
        assert_eq!(front(service, NOTE, &[]).await, is_locked());
        let head = ask(service, NOW, ("HEAD", FRONT_PATH), &[("host", NOTE)], "").await;
        assert_eq!(head, is_locked(), "the server leaves the body of it out");
        for body in [CONFIRMED, "", "read=twice"] {
            assert_eq!(view(service, NOTE, &[], body).await, is_locked());
        }
    }
    let cached = is_locked().headers;
    assert!(
        cached
            .iter()
            .any(|(name, value)| name == "cache-control" && value.contains("no-store")),
        "{cached:?}"
    );

    // The password comes first, and says nothing about the text.
    tell(&fixture, &with(Once::Unknown, true, true));
    assert_eq!(front(&fixture.internet, NOTE, &[]).await.status, 401);
    let refused = view(&fixture.internet, NOTE, &[], CONFIRMED).await;
    assert_eq!(refused.status, 401);
    let cookie = unlock(&fixture.internet, NOW, NOTE, RIGHT).await.cookie();
    assert_eq!(
        front(&fixture.internet, NOTE, &[&cookie]).await,
        is_locked()
    );
    assert_eq!(
        view(&fixture.internet, NOTE, &[&cookie], CONFIRMED).await,
        is_locked()
    );

    // The internet learns nothing of an internal one.
    tell(&fixture, &with(Once::Unknown, false, false));
    let never = "never.example.org";
    assert_eq!(
        front(&fixture.internet, NOTE, &[]).await,
        front(&fixture.internet, never, &[]).await
    );
    assert_eq!(
        view(&fixture.internet, NOTE, &[], CONFIRMED).await,
        view(&fixture.internet, never, &[], CONFIRMED).await
    );
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, is_locked());
    assert_eq!(marks_of(&fixture), []);

    // The operator says what it is: that nobody has read it, or that it counts as read.
    tell(&fixture, &with(Once::Unread(id(7)), true, false));
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, asks());
    tell(&fixture, &with(Once::Read, true, false));
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, is_read());
}

/// `app` and `edge` are updated one after the other. Until both are of the same build nobody reads a text, and none is used up.
#[tokio::test]
async fn a_file_of_an_older_or_newer_app_opens_nothing() {
    for format in [
        stuffcloud_edge_db::FORMAT - 1,
        stuffcloud_edge_db::FORMAT + 1,
    ] {
        let fixture = texts(Once::Unread(id(7)));
        let file = fixture.directory.path().join(FILE_NAME);
        // Where SQLite keeps `user_version` (its file format, 1.3).
        let mut bytes = std::fs::read(&file).unwrap();
        bytes[60..64].copy_from_slice(&format.to_be_bytes());
        std::fs::write(&file, bytes).unwrap();
        let read = stuffcloud_edge_db::check(fixture.directory.path());
        assert!(matches!(read, Err(EdgeDbError::Format(found)) if found == format));
        for service in [&fixture.lan, &fixture.internet] {
            assert_eq!(front(service, NOTE, &[]).await.status, 503);
            assert_eq!(view(service, NOTE, &[], CONFIRMED).await.status, 503);
        }
        assert_eq!(marks_of(&fixture), []);
        tell(&fixture, &with(Once::Unread(id(7)), true, false));
        assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, yes(id(7)));
    }
}

/// The acceptance criterion of #53: two first views at once result in exactly one success.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn of_many_at_once_exactly_one_reads_it() {
    let fixture = Arc::new(texts(Once::Unread(id(0))));
    for round in 1..=20 {
        tell(&fixture, &with(Once::Unread(id(round)), true, false));
        let all: Vec<_> = (0..12)
            .map(|visitor| {
                let fixture = Arc::clone(&fixture);
                tokio::spawn(async move {
                    // Both sides at once.
                    let service = if visitor % 2 == 0 {
                        &fixture.lan
                    } else {
                        &fixture.internet
                    };
                    view(service, NOTE, &[], CONFIRMED).await
                })
            })
            .collect();
        let mut reads = 0;
        for one in all {
            let got = one.await.unwrap();
            if got == yes(id(round)) {
                reads += 1;
            } else {
                assert_eq!(got, is_read());
            }
        }
        assert_eq!(reads, 1);
    }
}

/// Another process begins where the last one ended, whenever that was.
#[tokio::test]
async fn a_restart_does_not_bring_it_back() {
    let fixture = texts(Once::Unread(id(7)));
    let marks = fixture.directory.path().join(MARKS);
    // It ended right after the mark, before anybody was told.
    assert_eq!(mark(&marks, id(7)).unwrap(), Marking::First);
    let next = service(Side::Internet, fixture.directory.path(), Scheme::Https);
    assert_eq!(front(&next, NOTE, &[]).await, is_read());
    assert_eq!(view(&next, NOTE, &[], CONFIRMED).await, is_read());
}

#[tokio::test]
async fn nobody_gets_to_a_file_by_its_path() {
    let fixture = texts(Once::Unread(id(7)));
    let nothing = page(404, HeaderSet::Page, &MISSING);
    for once in [Once::Unread(id(7)), Once::Read] {
        tell(&fixture, &with(once, true, false));
        assert_eq!(authorize(&fixture.lan, NOW, NOTE, &[]).await, nothing);
        tell(&fixture, &with(once, true, true));
        let asked = authorize(&fixture.lan, NOW, NOTE, &[]).await;
        assert_eq!((asked.status, asked.body), (401, PASSWORD.html()));
        let cookie = unlock(&fixture.lan, NOW, NOTE, RIGHT).await.cookie();
        assert_eq!(
            authorize(&fixture.lan, NOW, NOTE, &[&cookie]).await,
            nothing,
            "not even with the password"
        );
    }
}

#[tokio::test]
async fn the_password_comes_first() {
    let fixture = fixture();
    tell(&fixture, &with(Once::Unread(id(7)), true, true));
    let service = &fixture.internet;
    let password = page(401, HeaderSet::PageForm, &PASSWORD);
    assert_eq!(front(service, NOTE, &[]).await, password);
    assert_eq!(view(service, NOTE, &[], CONFIRMED).await, password);
    // The cookie of another site is none here.
    let other = unlock(service, NOW, OPEN, RIGHT).await.cookie();
    assert_eq!(view(service, NOTE, &[&other], CONFIRMED).await, password);
    assert_eq!(
        marks_of(&fixture),
        [],
        "nothing was read without the password"
    );
    let cookie = unlock(service, NOW, NOTE, RIGHT).await.cookie();
    assert_eq!(front(service, NOTE, &[&cookie]).await, asks());
    assert_eq!(view(service, NOTE, &[&cookie], CONFIRMED).await, yes(id(7)));
    // Whether it was read is for those who know the password.
    assert_eq!(front(service, NOTE, &[]).await, password);
    assert_eq!(front(service, NOTE, &[&cookie]).await, is_read());
}

/// ZT-06: the side of the internet does not tell an internal text from no site, and cannot read it.
#[tokio::test]
async fn an_internal_text_is_unknown_to_the_internet() {
    let fixture = fixture();
    tell(&fixture, &with(Once::Unread(id(7)), false, false));
    let unknown = page(404, HeaderSet::Page, &UNKNOWN);
    for host in [NOTE, "never.example.org", "", OPEN] {
        assert_eq!(
            view(&fixture.internet, host, &[], CONFIRMED).await.status,
            { if host == OPEN { 401 } else { 404 } }
        );
    }
    assert_eq!(front(&fixture.internet, NOTE, &[]).await, unknown);
    assert_eq!(view(&fixture.internet, NOTE, &[], CONFIRMED).await, unknown);
    assert_eq!(marks_of(&fixture), []);
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, yes(id(7)));
}

#[tokio::test]
async fn only_our_own_form_reads_it() {
    let fixture = texts(Once::Unread(id(7)));
    let service = &fixture.internet;
    let own = ("origin", "https://note.example.org");
    let long = "a".repeat(MAX_BODY_BYTES + 1);
    for (headers, body, status) in [
        (vec![FORM], CONFIRMED, 403),
        (vec![FORM, ("origin", "null")], CONFIRMED, 403),
        (
            vec![FORM, ("origin", "https://open.example.org")],
            CONFIRMED,
            403,
        ),
        (
            vec![FORM, own, ("sec-fetch-site", "cross-site")],
            CONFIRMED,
            403,
        ),
        (vec![own], CONFIRMED, 400),
        (
            vec![("content-type", "application/json"), own],
            CONFIRMED,
            400,
        ),
        (vec![FORM, own], "", 400),
        (vec![FORM, own], "read=twice", 400),
        (vec![FORM, own], "password=x", 400),
        (vec![FORM, own], &long, 413),
    ] {
        let mut all = vec![("host", NOTE)];
        all.extend(headers);
        let got = ask(service, NOW, VIEW, &all, body).await;
        assert_eq!((got.status, got.body), (status, ERROR.html()));
    }
    assert_eq!(marks_of(&fixture), []);
    assert_eq!(view(service, NOTE, &[], CONFIRMED).await, yes(id(7)));
}

#[tokio::test]
async fn other_sites_have_no_text_to_read_and_a_text_without_a_password_none_to_give() {
    let fixture = texts(Once::Unread(id(7)));
    let service = &fixture.lan;
    let cookie = unlock(service, NOW, OPEN, RIGHT).await.cookie();
    let unknown = page(404, HeaderSet::Page, &UNKNOWN);
    assert_eq!(front(service, OPEN, &[&cookie]).await, unknown);
    assert_eq!(view(service, OPEN, &[&cookie], CONFIRMED).await, unknown);
    assert_eq!(unlock(service, NOW, NOTE, RIGHT).await, unknown);
}

/// No mark, no yes: a directory that is missing, full, or cannot be written to.
#[tokio::test]
async fn without_a_mark_nobody_reads_it() {
    let fixture = texts(Once::Unread(id(7)));
    let closed = page(503, HeaderSet::Page, &ERROR);
    let marks = fixture.directory.path().join(MARKS);
    std::fs::remove_dir(&marks).unwrap();
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, closed);
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, closed);
    let mut unset = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    unset.marks = None;
    std::fs::create_dir(&marks).unwrap();
    assert_eq!(front(&unset, NOTE, &[]).await, closed);
    assert_eq!(view(&unset, NOTE, &[], CONFIRMED).await, closed);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let mode = |bits| {
            std::fs::set_permissions(&marks, std::fs::Permissions::from_mode(bits)).unwrap();
        };
        mode(0o500);
        let refused = view(&fixture.lan, NOTE, &[], CONFIRMED).await;
        mode(0o700);
        assert_eq!(refused, closed);
    }
    // The text is still there for the first one after that.
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, asks());
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, yes(id(7)));
}

/// Something that happens after the head of a form was answered for and before its body ends.
struct Late<F> {
    event: Option<F>,
    body: Option<Bytes>,
}

impl<F: FnOnce() + Unpin> Body for Late<F> {
    type Data = Bytes;
    type Error = std::convert::Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _context: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Self::Error>>> {
        if let Some(event) = self.event.take() {
            event();
        }
        Poll::Ready(self.body.take().map(|body| Ok(Frame::data(body))))
    }
}

/// Somebody else reads the text, and `app` notes it and takes the mark away, all while the form of this visitor is on its way. Its own mark is the
/// first one then, and still it gets nothing.
#[tokio::test]
async fn whoever_is_first_only_because_the_mark_is_gone_already_reads_nothing() {
    for (then, expected) in [
        (Once::Read, is_read().status),
        (Once::Unknown, is_locked().status),
        (Once::Unread(id(8)), 409),
        (Once::Unread(id(7)), 200),
    ] {
        let fixture = texts(Once::Unread(id(7)));
        let request = Request::builder()
            .method(VIEW.0)
            .uri(VIEW.1)
            .header("host", NOTE)
            .header("origin", "https://note.example.org")
            .header(FORM.0, FORM.1)
            .header(CLIENT.0, CLIENT.1)
            .body(Late {
                event: Some(|| {
                    assert_eq!(marks_of(&fixture), [], "nobody has a mark now");
                    tell(&fixture, &with(then, true, false));
                }),
                body: Some(Bytes::from(CONFIRMED)),
            })
            .unwrap();
        let got = answer_to(&fixture.internet, NOW, request).await;
        assert_eq!(got.status, expected);
        assert_eq!(got == yes(id(7)), expected == 200);
        assert_eq!(marks_of(&fixture), [id(7)], "it did make one");
    }
}

/// The mark is there, but nobody can say that it is on the disk. Then the text is gone, and nobody has seen it.
#[cfg(unix)]
#[tokio::test]
async fn a_mark_that_may_not_be_on_the_disk_uses_the_text_up() {
    use std::os::unix::fs::PermissionsExt as _;
    let fixture = texts(Once::Unread(id(7)));
    let marks = fixture.directory.path().join(MARKS);
    let mode = |bits| {
        std::fs::set_permissions(&marks, std::fs::Permissions::from_mode(bits)).unwrap();
    };
    // A file can be made there, but the directory cannot be opened to bring it to the disk.
    mode(0o300);
    let refused = view(&fixture.lan, NOTE, &[], CONFIRMED).await;
    mode(0o700);
    assert_eq!(refused, page(503, HeaderSet::Page, &ERROR));
    assert_eq!(marks_of(&fixture), [id(7)]);
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, is_read());
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, is_read());
}

/// Each request from the internet could write a line, as long as the marks cannot be used.
#[tokio::test]
async fn a_directory_that_cannot_be_used_is_in_the_log_once_a_minute() {
    let fixture = texts(Once::Unread(id(7)));
    std::fs::remove_dir(fixture.directory.path().join(MARKS)).unwrap();
    let mut unset = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    unset.marks = None;
    for service in [&fixture.lan, &unset] {
        let last = || service.marks_warned.load(Ordering::Relaxed);
        for later in [0, 1, 59_999] {
            let got = service.front(&host_only(), NOW + later).await;
            assert_eq!(got.status(), 503);
            assert_eq!(last(), NOW, "one line");
        }
        let got = service.front(&host_only(), NOW + 60_000).await;
        assert_eq!((got.status().as_u16(), last()), (503, NOW + 60_000));
    }
    assert_eq!(fixture.internet.marks_warned.load(Ordering::Relaxed), 0);
}

fn host_only() -> HeaderMap {
    let mut headers = HeaderMap::new();
    let _none = headers.insert(HOST, NOTE.parse().unwrap());
    headers
}

/// Between the look at the file and the mark `app` can have written another file, and taken away the mark of somebody who was first.
#[tokio::test]
async fn what_the_file_says_after_the_mark_counts() {
    let fixture = texts(Once::Unread(id(7)));
    let service = &fixture.lan;
    let address = SiteAddress::parse(&[NOTE.as_bytes()]).unwrap();
    let after = async || {
        let answer = service.after_mark(&address, id(7)).await;
        (
            answer.status().as_u16(),
            answer.headers().contains_key(TEXT_HEADER),
        )
    };
    assert_eq!(after().await, (200, true));
    for (contents, status) in [
        (with(Once::Read, true, false), 410),
        (with(Once::Unknown, true, false), 423),
        (with(Once::Unread(id(8)), true, false), 409),
        (contents(1, vec![key(1)]), 404),
    ] {
        tell(&fixture, &contents);
        assert_eq!(after().await, (status, false));
    }
    std::fs::remove_file(fixture.directory.path().join(FILE_NAME)).unwrap();
    assert_eq!(after().await, (503, false));
}

#[tokio::test]
async fn a_flood_of_forms_gets_no_more_places_than_there_are() {
    let fixture = texts(Once::Unread(id(7)));
    let all = fixture
        .lan
        .forms
        .acquire_many(u32::try_from(FORMS).unwrap())
        .await
        .unwrap();
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await.status, 429);
    // Looking needs none, and the other side has its own.
    assert_eq!(front(&fixture.lan, NOTE, &[]).await, asks());
    assert_eq!(marks_of(&fixture), []);
    drop(all);
    assert_eq!(view(&fixture.lan, NOTE, &[], CONFIRMED).await, yes(id(7)));
}
