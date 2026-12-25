//! Tests of the parts of the route that need no app. Those of the whole are in `tests/integration/site_archive.rs`.

use super::*;

const fn needs(bytes: u64, files: u64, folders: u64) -> SiteUsage {
    SiteUsage {
        bytes,
        files,
        folders,
    }
}

const fn wants(bytes: u64, files: u64, folders: u64) -> Usage {
    Usage {
        bytes,
        files,
        folders,
    }
}

#[test]
fn only_what_is_missing_is_reserved() {
    let ahead = needs(100, 10, 5);
    let nothing = needs(0, 0, 0);
    for (wanted, reserved, ahead, missing_now) in [
        (wants(0, 0, 0), nothing, ahead, nothing),
        (wants(1, 1, 1), nothing, ahead, needs(101, 11, 6)),
        (wants(1, 1, 1), nothing, nothing, needs(1, 1, 1)),
        (wants(101, 11, 6), needs(101, 11, 6), ahead, nothing),
        (
            wants(102, 11, 6),
            needs(101, 11, 6),
            ahead,
            needs(101, 0, 0),
        ),
        (wants(101, 12, 6), needs(101, 11, 6), ahead, needs(0, 11, 0)),
        (wants(101, 11, 7), needs(101, 11, 6), ahead, needs(0, 0, 6)),
        (wants(5, 5, 5), needs(9, 9, 9), nothing, nothing),
    ] {
        let now = missing(wanted, reserved, ahead);
        assert_eq!(now, missing_now, "{wanted:?} of {reserved:?}");
    }
}

#[test]
fn an_archive_says_what_it_is() {
    let checked = |sent: Option<&str>| {
        let mut request = Request::post("/");
        if let Some(sent) = sent {
            request = request.header("content-type", sent);
        }
        check_type(&request.body(()).unwrap().into_parts().0)
    };
    for sent in [
        "application/zip",
        "Application/ZIP",
        "application/zip; charset=binary",
        "application/x-zip-compressed",
        "application/octet-stream",
        " application/zip ",
    ] {
        assert!(checked(Some(sent)).is_ok(), "{sent}");
    }
    for sent in [
        None,
        Some(""),
        Some("application/json"),
        Some("application/x-tar"),
        Some("application/gzip"),
        Some("application/zip+x"),
        Some("text/plain; application/zip"),
    ] {
        let problem = checked(sent).unwrap_err();
        assert_eq!(
            problem.kind(),
            ProblemKind::UnsupportedMediaType,
            "{sent:?}"
        );
        assert!(problem.body().detail.unwrap().contains("application/zip"));
    }
}

fn source() -> (mpsc::Sender<Option<Vec<u8>>>, Unpacked) {
    let (sender, pieces) = mpsc::channel(4);
    let source = Unpacked {
        pieces,
        piece: Vec::new(),
        given: 0,
        over: false,
    };
    (sender, source)
}

/// What never comes fails the test instead of holding it up.
async fn soon<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(10), work)
        .await
        .unwrap()
}

#[tokio::test]
async fn a_file_comes_out_as_it_went_in() {
    let (sender, mut source) = source();
    for piece in [
        Some(b"one".to_vec()),
        Some(Vec::new()),
        Some(b"two".to_vec()),
        None,
    ] {
        sender.send(piece).await.unwrap();
    }
    let mut two = [0; 2];
    let mut out: Vec<u8> = Vec::new();
    loop {
        let read = soon(source.read(&mut two)).await.unwrap();
        if read == 0 {
            break;
        }
        out.extend(two.get(..read).unwrap());
    }
    assert_eq!(out, b"onetwo");
    // It stays over, although the sender is still there.
    assert_eq!(soon(source.read(&mut two)).await.unwrap(), 0);
}

/// A file whose end was not said is not whole: the store must not keep it as one that is.
#[tokio::test]
async fn a_file_without_an_end_fails() {
    let (sender, mut source) = source();
    sender.send(Some(b"one".to_vec())).await.unwrap();
    drop(sender);
    let mut out = Vec::new();
    let error = soon(source.read_to_end(&mut out)).await.unwrap_err();
    assert_eq!(
        error.to_string(),
        "the archive did not come to the end of the file"
    );
    assert_eq!(out, b"one");
}

#[test]
fn a_version_counts_as_a_whole() {
    let change = all_of(wants(3, 2, u64::MAX));
    assert_eq!(
        (change.bytes, change.files, change.folders),
        (3, 2, i64::MAX)
    );
}
