use std::future::Future;

use stuffcloud_core::text_settings::TextSettings;

use super::*;

const SECOND: Duration = Duration::from_secs(1);

/// The room of an instance with texts of so many kilobytes.
fn room(text_kilobytes: u32) -> Room {
    let settings = TextSettings {
        text_kilobytes,
        ..TextSettings::default()
    };
    Room::of(&settings, None)
}

fn usual() -> Room {
    room(2000)
}

fn quick() -> AnswerLimits {
    AnswerLimits {
        wait: Duration::from_millis(120),
        ..AnswerLimits::default()
    }
}

/// Waits for the answer to a request, and not until the test program is stopped.
async fn in_time<T>(work: impl Future<Output = T>) -> T {
    tokio::time::timeout(Duration::from_secs(10), work)
        .await
        .expect("nobody waits for ever")
}

/// What the account is told that gets no place.
async fn no_place(answers: &TextAnswers, user_id: i64) -> Problem {
    in_time(answers.begin(user_id, usual(), Shares::ONE))
        .await
        .unwrap_err()
}

#[test]
fn the_limits_of_every_instance() {
    let limits = AnswerLimits::default();
    assert_eq!(limits.total, 4);
    assert_eq!(
        limits.patience,
        Patience {
            stalled: 10 * SECOND,
            grace: 30 * SECOND,
            bytes_per_second: 131_072,
        }
    );
    assert_eq!((limits.wait, limits.reserve), (5 * SECOND, 30 * SECOND));
    assert_eq!((limits.regain, limits.least), (5, SECOND / 4));
    assert_eq!(limits.longest_pause, 300 * SECOND);
    assert_eq!(limits.waiting, 4);
}

#[tokio::test]
async fn a_place_is_waited_for() {
    let answers = Arc::new(TextAnswers::new(quick()));
    let first = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    let began = Instant::now();
    let refused = no_place(&answers, 1).await;
    assert!(began.elapsed() >= quick().wait);
    let said = refused.body().detail.unwrap();
    assert!(
        said.starts_with("1 answers with a text of this account"),
        "{said}"
    );

    let mut others = Vec::new();
    for user_id in 2..=4 {
        others.push(answers.begin(user_id, usual(), Shares::ONE).await.unwrap());
    }
    let refused = no_place(&answers, 5).await;
    let said = refused.body().detail.unwrap();
    assert!(said.starts_with("as many answers with a text"), "{said}");

    // One that ends in time is enough, and here there is time.
    drop((first, others));
    let answers = Arc::new(TextAnswers::new(AnswerLimits {
        wait: 600 * SECOND,
        ..AnswerLimits::default()
    }));
    let first = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    let mut others = Vec::new();
    for user_id in 2..=4 {
        others.push(answers.begin(user_id, usual(), Shares::ONE).await.unwrap());
    }
    let waiting = tokio::spawn({
        let answers = Arc::clone(&answers);
        async move { answers.begin(5, usual(), Shares::ONE).await.is_ok() }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(first);
    assert!(in_time(waiting).await.unwrap());
}

/// The finding: thousands of requests of one account waited at once, and each took memory.
#[tokio::test]
async fn few_requests_of_an_account_wait() {
    let answers = Arc::new(TextAnswers::new(AnswerLimits {
        wait: 600 * SECOND,
        ..AnswerLimits::default()
    }));
    let first = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    let wait = |user_id| {
        let answers = Arc::clone(&answers);
        tokio::spawn(async move { answers.begin(user_id, usual(), Shares::ONE).await })
    };
    let waiting: Vec<_> = (0..4).map(|_| wait(1)).collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The fifth is told why there is no place, and does not wait: `no_place` would give up long before.
    let refused = no_place(&answers, 1).await;
    let said = refused.body().detail.unwrap();
    assert!(
        said.starts_with("1 answers with a text of this account"),
        "{said}"
    );
    // It is no matter of the others, and whoever waited gets a place.
    drop(answers.begin(2, usual(), Shares::ONE).await.unwrap());
    drop(first);
    for request in waiting {
        drop(in_time(request).await.unwrap().unwrap());
    }
    // Nobody waits any more, so others can.
    let place = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    let again = wait(1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(place);
    assert!(in_time(again).await.unwrap().is_ok());
}

#[tokio::test]
async fn whoever_held_a_place_for_long_has_to_pause() {
    let answers = TextAnswers::new(quick());
    let mut place = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    place.since = Instant::now().checked_sub(40 * SECOND).unwrap();
    drop(place);
    let refused = no_place(&answers, 1).await;
    let said = refused.body().detail.unwrap();
    assert!(said.contains("took answers with a text"), "{said}");
    assert!(answers.begin(2, usual(), Shares::ONE).await.is_ok());
    let now = Instant::now();
    assert!(answers.held.counted(1, now).is_some());
    answers.sweep(now + 201 * SECOND);
    assert_eq!(answers.held.counted(1, now), None);
}

#[tokio::test]
async fn a_quick_answer_counts_a_little() {
    let answers = TextAnswers::new(quick());
    let place = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    let now = place.since;
    place.count(now);
    assert_eq!(answers.held.counted(1, now), Some(SECOND / 4));
    // The next one comes on top of it.
    place.count(now);
    assert_eq!(answers.held.counted(1, now), Some(SECOND / 2));
}

/// A large answer takes more of the room, and there is more. Nobody has a second one.
#[tokio::test]
async fn a_large_answer_takes_more_places() {
    let answers = TextAnswers::new(quick());
    let (large, whole) = (room(10_000), Shares::of_text(10_000_000));
    let first = answers.begin(1, large, whole).await.unwrap();
    let begin = |user_id, shares| in_time(answers.begin(user_id, large, shares));
    assert!(begin(1, Shares::ONE).await.is_err());
    // What the others had besides the usual one is there for them, and no more.
    assert!(begin(2, whole).await.is_err());
    let mut others = Vec::new();
    for user_id in 2..=4 {
        others.push(begin(user_id, Shares::ONE).await.unwrap());
    }
    assert!(begin(5, Shares::ONE).await.is_err());
    drop(others);

    // The admin allows less now. The large one goes on and nobody gets more memory, until it is done.
    assert!(
        in_time(answers.begin(2, usual(), Shares::ONE))
            .await
            .is_err()
    );
    drop(first);
    assert!(
        in_time(answers.begin(2, usual(), Shares::ONE))
            .await
            .is_ok()
    );
}

/// The time of a large one counts for each of its places, and the reserve is as much larger.
#[tokio::test]
async fn a_large_answer_takes_more_of_the_time() {
    let answers = TextAnswers::new(quick());
    let (large, whole) = (room(10_000), Shares::of_text(10_000_000));
    let place = answers.begin(1, large, whole).await.unwrap();
    let now = place.since;
    place.count(now + 30 * SECOND);
    let at = now + 30 * SECOND;
    assert_eq!(answers.held.counted(1, at), Some(150 * SECOND));
    assert_eq!(answers.held.pause(1, at), Duration::ZERO);
    place.count(at);
    assert_eq!(answers.held.pause(1, at), 300 * SECOND, "never longer");
    drop(place);
    // With the defaults the same time is more than what is free.
    let place = answers.begin(2, usual(), Shares::ONE).await.unwrap();
    let at = place.since + 40 * SECOND;
    place.count(at);
    assert_eq!(answers.held.pause(2, at), 50 * SECOND);
}
