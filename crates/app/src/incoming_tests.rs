use std::collections::VecDeque;

use hyper::HeaderMap;
use hyper::body::Frame;
use tokio::io::AsyncReadExt;

use super::*;

enum Piece {
    Data(&'static [u8]),
    Trailers,
    Pause(u64),
    Fail,
}

struct Script {
    pieces: VecDeque<Piece>,
    pause: Option<Pin<Box<Sleep>>>,
}

impl hyper::body::Body for Script {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, io::Error>>> {
        loop {
            if let Some(pause) = &mut self.pause {
                ready!(pause.as_mut().poll(cx));
                self.pause = None;
            }
            return Poll::Ready(match self.pieces.pop_front() {
                None => None,
                Some(Piece::Data(data)) => Some(Ok(Frame::data(Bytes::from_static(data)))),
                Some(Piece::Trailers) => Some(Ok(Frame::trailers(HeaderMap::new()))),
                Some(Piece::Fail) => Some(Err(io::Error::other("the line is dead"))),
                Some(Piece::Pause(millis)) => {
                    self.pause = Some(Box::pin(sleep(Duration::from_millis(millis))));
                    continue;
                }
            });
        }
    }
}

const LONG: u64 = 60_000;

fn incoming(
    pieces: impl IntoIterator<Item = Piece>,
    length: u64,
    idle: u64,
    longest: u64,
) -> Incoming {
    let body = Body::new(Script {
        pieces: pieces.into_iter().collect(),
        pause: None,
    });
    let time = Duration::from_millis;
    let limits = UploadLimits {
        idle: time(idle),
        longest: time(longest),
        ..UploadLimits::default()
    };
    Incoming::new(body, length, limits)
}

/// #503: a client that sends a few bytes now and then held its place for an hour.
#[tokio::test]
async fn a_body_has_a_least_speed() {
    let crawl = |pieces: Vec<Piece>, length, grace, bytes_per_second| async move {
        let body = Body::new(Script {
            pieces: pieces.into(),
            pause: None,
        });
        let limits = UploadLimits {
            grace: Duration::from_millis(grace),
            bytes_per_second,
            ..UploadLimits::default()
        };
        let mut incoming = Incoming::new(body, length, limits);
        let mut content = Vec::new();
        let _result = incoming.read_to_end(&mut content).await;
        (content.len(), incoming.broken())
    };
    let slow = |count| {
        let pieces = (0..count).flat_map(|_| [Piece::Pause(60), Piece::Data(b"abcde")]);
        pieces.collect::<Vec<_>>()
    };
    let crawling = Some(Broken::Crawling);
    // Nobody is this fast, so the first wait is too long; and the waits count together.
    assert_eq!(crawl(slow(2), 100, 0, u64::MAX).await, (0, crawling));
    let (length, broken) = crawl(slow(10), 100, 400, u64::MAX).await;
    assert!(length < 50 && broken == crawling, "{length} {broken:?}");
    // Five bytes pay for the time in which they come, and what is there pays for later waits.
    assert_eq!(crawl(slow(2), 10, 0, 5).await, (10, None));
    assert_eq!(crawl(slow(2), 11, 0, 5).await, (10, Some(Broken::Cut)));
    // The last bytes are welcome however late they come.
    assert_eq!(crawl(slow(1), 5, 0, u64::MAX).await, (5, None));
    // Whoever does not let us wait is not slow.
    let ready = vec![Piece::Data(b"abcde"), Piece::Data(b"abcde")];
    assert_eq!(crawl(ready, 11, 0, u64::MAX).await, (10, Some(Broken::Cut)));
}

/// What arrives of `pieces`, and why it ended.
async fn read(
    pieces: impl IntoIterator<Item = Piece>,
    length: u64,
    idle: u64,
    longest: u64,
) -> Result<Vec<u8>, Broken> {
    let mut incoming = incoming(pieces, length, idle, longest);
    let mut content = Vec::new();
    match incoming.read_to_end(&mut content).await {
        Ok(_length) => {
            assert_eq!(incoming.broken(), None);
            Ok(content)
        }
        Err(error) => {
            // The store may log its source.
            assert_eq!(error.to_string(), "the body did not arrive");
            Err(incoming.broken().unwrap())
        }
    }
}

#[tokio::test]
async fn a_body_is_exactly_as_long_as_announced() {
    let pieces = || {
        [
            Piece::Data(b"ab"),
            Piece::Data(b""),
            Piece::Trailers,
            Piece::Data(b"c"),
        ]
    };
    assert_eq!(read(pieces(), 3, LONG, LONG).await, Ok(b"abc".to_vec()));
    assert_eq!(read(pieces(), 4, LONG, LONG).await, Err(Broken::Cut));
    assert_eq!(read(pieces(), 2, LONG, LONG).await, Err(Broken::TooLong));
    assert_eq!(read(pieces(), 1, LONG, LONG).await, Err(Broken::TooLong));
    assert_eq!(read([], 0, LONG, LONG).await, Ok(Vec::new()));
    assert_eq!(read([], 1, LONG, LONG).await, Err(Broken::Cut));
    let dead = [Piece::Data(b"abc"), Piece::Fail];
    assert_eq!(read(dead, 3, LONG, LONG).await, Err(Broken::Cut));
}

#[tokio::test]
async fn a_large_piece_is_read_in_small_ones() {
    let mut incoming = incoming([Piece::Data(b"abcde")], 5, LONG, LONG);
    let mut two = [0; 2];
    for expected in [b"ab", b"cd"] {
        assert_eq!(incoming.read(&mut two).await.unwrap(), 2);
        assert_eq!(&two, expected);
    }
    assert_eq!(incoming.read(&mut two).await.unwrap(), 1);
    assert_eq!(incoming.read(&mut two).await.unwrap(), 0);
}

#[tokio::test]
async fn a_body_that_stops_is_given_up() {
    let stalled = [Piece::Data(b"a"), Piece::Pause(LONG), Piece::Data(b"b")];
    assert_eq!(read(stalled, 2, 20, LONG).await, Err(Broken::Stalled));
    let silent = [Piece::Pause(LONG)];
    assert_eq!(read(silent, 2, 20, LONG).await, Err(Broken::Stalled));
}

/// Each wait is new: many short ones are no long one.
#[tokio::test]
async fn a_body_with_pauses_arrives() {
    let pieces = (0..10).flat_map(|_| [Piece::Pause(60), Piece::Data(b"a")]);
    assert_eq!(read(pieces, 10, 400, LONG).await, Ok(vec![b'a'; 10]));
}

#[tokio::test]
async fn a_body_has_an_end_in_time() {
    // While it waits, and while something is always there.
    let waits = [Piece::Data(b"a"), Piece::Pause(LONG)];
    assert_eq!(read(waits, 2, LONG, 30).await, Err(Broken::TooSlow));
    let mut busy = incoming([Piece::Data(b"a"), Piece::Data(b"b")], 2, LONG, 30);
    let mut one = [0; 1];
    assert_eq!(busy.read(&mut one).await.unwrap(), 1);
    std::thread::sleep(Duration::from_millis(40));
    let _error = busy.read(&mut one).await.unwrap_err();
    assert_eq!(busy.broken(), Some(Broken::TooSlow));
}

/// A disk that is slow is no fault of the client: only the time in which nothing came counts.
#[tokio::test]
async fn a_slow_reader_does_not_stall_the_body() {
    let pieces = [Piece::Data(b"a"), Piece::Pause(5), Piece::Data(b"b")];
    let mut slow = incoming(pieces, 2, 200, LONG);
    let mut one = [0; 1];
    assert_eq!(slow.read(&mut one).await.unwrap(), 1);
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(slow.read(&mut one).await.unwrap(), 1);
    assert_eq!(slow.read(&mut one).await.unwrap(), 0);
}
