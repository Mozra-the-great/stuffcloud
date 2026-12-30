//! Reports about sites (H-11, #55, ADR 0082).

use stuffcloud_core::platform_page::{NOT_REPORTED, Page, REPORT_SITE, REPORTED, TOO_MANY_REPORTS};
use stuffcloud_core::site_report::{MAX_FORM_BYTES, Reason};
use stuffcloud_edge_db::reports::PER_HOST;

use super::*;

const PAGE: (&str, &str) = ("GET", REPORT_PATH);
const SEND: (&str, &str) = ("POST", REPORT_PATH);
const FILLED: &str = "reason=phishing&note=It+is+a+copy.%0D%0ALook%21%00";

fn shows(status: u16, headers: &[(&str, &str)], page: &Page<'_>) -> Got {
    let form = if status == 200 && *page == REPORT_SITE {
        HeaderSet::PageForm
    } else {
        HeaderSet::Page
    };
    let more: Vec<_> = headers.iter().copied().chain([HTML]).collect();
    Got {
        status,
        headers: set(form, &more),
        body: page.html(),
    }
}

async fn report(service: &Service, host: &str, client: &str, body: &str) -> Got {
    let origin = format!("https://{host}");
    let client = ("x-forwarded-for", client);
    let headers = [("host", host), ("origin", &origin), FORM, client];
    ask(service, NOW, SEND, &headers, body).await
}

fn waiting(fixture: &Fixture) -> Vec<Report> {
    std::fs::read_dir(fixture.directory.path().join(REPORTS))
        .unwrap()
        .map(|entry| {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            assert!(ReportId::of_file(&name).is_some(), "{name}");
            Report::from_file(&std::fs::read(entry.path()).unwrap()).unwrap()
        })
        .collect()
}

#[tokio::test]
async fn a_report_is_kept_as_it_was_sent_and_without_its_sender() {
    let fixture = fixture();
    let sent = report(&fixture.internet, OPEN, "192.0.2.1", FILLED).await;
    assert_eq!(sent, shows(200, &[], &REPORTED));
    let expected = Report {
        host: OPEN.to_owned(),
        reason: Reason::Phishing,
        note: "It is a copy.\nLook!\u{fffd}".to_owned(),
        at: NOW,
    };
    assert_eq!(waiting(&fixture), [expected]);
    // Each has a name of its own.
    let again = report(&fixture.lan, OPEN, "192.0.2.1", FILLED).await;
    assert_eq!(again.status, 200);
    assert_eq!(waiting(&fixture).len(), 2);
}

/// `edge` does not know most sites, and says nothing that would tell one from the other.
#[tokio::test]
async fn the_answer_is_the_same_whatever_is_at_the_address() {
    let fixture = fixture();
    // Not even the file of `app` is needed.
    for has_file in [true, false] {
        if !has_file {
            std::fs::remove_file(fixture.directory.path().join(FILE_NAME)).unwrap();
        }
        for service in [&fixture.lan, &fixture.internet] {
            for host in [OPEN, HOME, "never.example.org"] {
                let page = ask(service, NOW, PAGE, &[("host", host)], "").await;
                assert_eq!(page, shows(200, &[], &REPORT_SITE), "{host}");
                let sent = report(service, host, "192.0.2.1", FILLED).await;
                assert_eq!(sent, shows(200, &[], &REPORTED), "{host}");
            }
        }
    }
}

#[tokio::test]
async fn what_our_page_does_not_send_is_refused() {
    let fixture = fixture();
    let host = ("host", OPEN);
    let own = ("origin", "https://open.example.org");
    let too_long = "x".repeat(MAX_FORM_BYTES + 1);
    let longest = "x".repeat(MAX_FORM_BYTES);
    let foreign = ("origin", "https://evil.example.net");
    let plain = ("content-type", "text/plain");
    for (headers, body, status) in [
        (&[own, FORM][..], FILLED, 404),
        (&[host, host, own, FORM], FILLED, 404),
        (&[("host", "Open.example.org"), own, FORM], FILLED, 404),
        (&[host, FORM], FILLED, 403),
        (&[host, foreign, FORM], FILLED, 403),
        (
            &[host, ("origin", "http://open.example.org"), FORM],
            FILLED,
            403,
        ),
        (&[host, own], FILLED, 400),
        (&[host, own, plain], FILLED, 400),
        (&[host, own, FORM], "", 400),
        (&[host, own, FORM], "reason=spam&note=", 400),
        (&[host, own, FORM], "password=a", 400),
        (&[host, own, FORM], &longest, 400),
        (&[host, own, FORM], &too_long, 413),
    ] {
        let got = ask(&fixture.lan, NOW, SEND, headers, body).await;
        let page = if status == 404 { &UNKNOWN } else { &ERROR };
        assert_eq!(got, shows(status, &[], page), "{headers:?}");
    }
    assert_eq!(waiting(&fixture), []);
}

/// A script of the site can send its visitor's form only where the visitor sees it.
#[tokio::test]
async fn a_script_cannot_report_in_silence() {
    let fixture = fixture();
    let own = [
        ("host", OPEN),
        ("origin", "https://open.example.org"),
        FORM,
        ("x-forwarded-for", "192.0.2.1"),
    ];
    let mode = |value| ("sec-fetch-mode", value);
    let dest = |value| ("sec-fetch-dest", value);
    for more in [
        &[mode("cors"), dest("empty")][..],
        &[mode("no-cors"), dest("document")],
        &[mode("same-origin")],
        &[mode("")],
        &[dest("empty")],
        &[mode("navigate"), dest("iframe")],
        &[mode("navigate"), mode("cors")],
    ] {
        let headers = [&own[..], more].concat();
        let got = ask(&fixture.lan, NOW, SEND, &headers, FILLED).await;
        assert_eq!(got, shows(403, &[], &ERROR), "{more:?}");
    }
    assert_eq!(waiting(&fixture), []);
    // They used up nothing, and browsers that do not say it send as before.
    for more in [&[mode("navigate"), dest("document")][..], &[]] {
        let headers = [&own[..], more].concat();
        let got = ask(&fixture.lan, NOW, SEND, &headers, FILLED).await;
        assert_eq!(got, shows(200, &[], &REPORTED), "{more:?}");
    }
}

#[tokio::test]
async fn a_slow_body_takes_a_place_and_no_more_time_than_others() {
    let fixture = fixture();
    let mut service = service(Side::Internet, fixture.directory.path(), Scheme::Https);
    service.body_time = Duration::from_millis(20);
    let headers = [("host", OPEN), ("origin", "https://open.example.org"), FORM];
    let request = |body| {
        let mut request = form_with(&headers, body);
        *request.uri_mut() = Uri::from_static(REPORT_PATH);
        request
    };
    let slow = answer_to(&service, NOW, request(pieces(1, End::Stops).0)).await;
    assert_eq!(slow, shows(408, &[], &ERROR));
    service.forms = Semaphore::new(0);
    let (body, taken) = pieces(2, End::Ends);
    let refused = answer_to(&service, NOW, request(body)).await;
    assert_eq!(
        refused,
        shows(429, &[("retry-after", "1")], &TOO_MANY_REPORTS)
    );
    assert_eq!(taken.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn too_many_reports_wait() {
    let fixture = fixture();
    let service = &fixture.internet;
    for _ in 0..2 {
        assert_eq!(report(service, OPEN, "192.0.2.1", FILLED).await.status, 200);
    }
    let third = report(service, OPEN, "192.0.2.1", FILLED).await;
    let hour = [("retry-after", "3600")];
    assert_eq!(third, shows(429, &hour, &TOO_MANY_REPORTS));
    assert_eq!(report(service, OPEN, "192.0.2.2", FILLED).await.status, 200);
    assert_eq!(waiting(&fixture).len(), 3);
    // An address of a local network is no visitor of the internet, so only the pace of the site counts.
    for _ in 0..7 {
        assert_eq!(report(service, OPEN, "10.0.0.1", FILLED).await.status, 200);
    }
    let last = report(service, OPEN, "10.0.0.1", FILLED).await;
    assert_eq!(last.header(&RETRY_AFTER), Some("30"));
}

#[tokio::test]
async fn what_cannot_be_kept_is_not_thanked_for() {
    let fixture = fixture();
    let refused = shows(503, &[], &NOT_REPORTED);
    let directory = fixture.directory.path().join(REPORTS);
    let mailbox = Mailbox::new(directory.clone());
    for number in 0..PER_HOST {
        let id = ReportId::from_bytes([u8::try_from(number).unwrap(); 16]);
        let about = Report {
            host: OPEN.to_owned(),
            reason: Reason::Other,
            note: String::new(),
            at: 1,
        };
        assert_eq!(mailbox.put(id, &about).unwrap(), Delivery::Kept);
    }
    assert_eq!(
        report(&fixture.lan, OPEN, "192.0.2.1", FILLED).await,
        refused
    );
    assert_eq!(
        report(&fixture.lan, HOME, "192.0.2.1", FILLED).await.status,
        200
    );
    std::fs::remove_dir_all(&directory).unwrap();
    assert_eq!(
        report(&fixture.lan, HOME, "192.0.2.1", FILLED).await,
        refused
    );
    // Without the setting nobody is asked to write one.
    let mut without = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    without.reports = None;
    let page = ask(&without, NOW, PAGE, &[("host", OPEN)], "").await;
    assert_eq!(page, refused);
    assert_eq!(report(&without, OPEN, "192.0.2.1", FILLED).await, refused);
}

/// Without a new report the hash of an address does not stay either.
#[tokio::test]
async fn who_reported_is_forgotten_in_time() {
    let fixture = fixture();
    let service = service(Side::Lan, fixture.directory.path(), Scheme::Https);
    let one = Some("192.0.2.1".parse().unwrap());
    assert_eq!(service.report_paces.admit(one, OPEN, 1), Ok(()));
    assert_eq!(service.report_paces.remembered(), [1; 4]);
    let service = Arc::new(service);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let (stop, stopped) = tokio::sync::watch::channel(false);
    let limits = crate::server::Limits {
        tidy_every: Duration::from_millis(1),
        ..crate::server::LIMITS
    };
    let serving = tokio::spawn(crate::server::serve(
        listener,
        Arc::clone(&service),
        limits,
        stopped,
    ));
    tokio::time::timeout(Duration::from_secs(10), async {
        while service.report_paces.remembered() != [0; 4] {
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    })
    .await
    .unwrap();
    stop.send(true).unwrap();
    serving.await.unwrap();
}
