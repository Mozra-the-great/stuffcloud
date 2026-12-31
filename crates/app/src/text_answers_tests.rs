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

/// A place that is free. A test with a long wait ends here soon when there is none.
async fn place(answers: &TextAnswers, user_id: i64) -> AnswerPlace {
    in_time(answers.begin(user_id, usual(), Shares::ONE))
        .await
        .unwrap()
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
    assert_eq!((limits.waiting, limits.waiting_links), (4, 32));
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
    let first = place(&answers, 1).await;
    let mut others = Vec::new();
    for user_id in 2..=4 {
        others.push(place(&answers, user_id).await);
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
    let first = place(&answers, 1).await;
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
    drop(place(&answers, 2).await);
    drop(first);
    for request in waiting {
        drop(in_time(request).await.unwrap().unwrap());
    }
    // Nobody waits any more, so others can.
    let place = place(&answers, 1).await;
    let again = wait(1);
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(place);
    assert!(in_time(again).await.unwrap().is_ok());
}

/// The finding: each owner had four waiting requests with a link and there was no bound for all of them, so accounts that work together could take
/// the places of strangers.
#[tokio::test]
async fn few_requests_with_a_link_wait_in_all() {
    let answers = Arc::new(TextAnswers::new(AnswerLimits {
        wait: 600 * SECOND,
        ..AnswerLimits::default()
    }));
    let mut taken = Vec::new();
    for user_id in 1..=4 {
        taken.push(place(&answers, user_id).await);
    }
    let wait = |holder: Holder| {
        let answers = Arc::clone(&answers);
        tokio::spawn(async move { answers.begin(holder, usual(), Shares::ONE).await })
    };
    let waiting = |line: &Arc<Places>, count: usize| {
        let line = Arc::clone(line);
        in_time(async move {
            while line.in_use() < count {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            assert_eq!(line.in_use(), count);
        })
    };
    let links: Vec<_> = (0..32).map(|n| wait(Holder::Links(100 + n / 4))).collect();
    waiting(&answers.waiting_links, 32).await;
    // The next one goes at once, also when its owner has none that waits.
    let refused = in_time(answers.begin(Holder::Links(200), usual(), Shares::ONE)).await;
    let said = refused.unwrap_err().body().detail.unwrap();
    assert!(said.starts_with("as many answers with a text"), "{said}");
    // Accounts wait as before.
    let account = wait(Holder::Account(100));
    waiting(&answers.waiting, 1).await;
    // One place is free again, and one more can wait.
    links.first().unwrap().abort();
    waiting_ends(&answers.waiting_links, 31).await;
    let next = wait(Holder::Links(200));
    waiting(&answers.waiting_links, 32).await;
    for request in links.into_iter().skip(1).chain([account, next]) {
        request.abort();
    }
    waiting_ends(&answers.waiting_links, 0).await;
}

/// All clients without an account together have one answer, and as many requests that wait as one account.
#[tokio::test]
async fn strangers_together_are_like_one_account() {
    let answers = Arc::new(TextAnswers::new(AnswerLimits {
        wait: Duration::from_mins(1),
        ..AnswerLimits::default()
    }));
    let begin = |line: i64| answers.begin(Holder::Stranger(line), usual(), Shares::ONE);
    let first = in_time(begin(1)).await.unwrap();
    let waiting: Vec<_> = (2..6)
        .map(|line| {
            let answers = Arc::clone(&answers);
            tokio::spawn(async move {
                answers
                    .begin(Holder::Stranger(line), usual(), Shares::ONE)
                    .await
            })
        })
        .collect();
    in_time(async {
        while answers.waiting_links.in_use() < 4 {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    let said = in_time(begin(6)).await.unwrap_err().body().detail.unwrap();
    assert!(
        said.starts_with("1 answers with a text of clients without an account"),
        "{said}"
    );
    let _account = place(&answers, 1).await;
    for request in waiting {
        request.abort();
    }
    drop(first);
}

/// Waits until no more than `count` requests wait.
async fn waiting_ends(line: &Arc<Places>, count: usize) {
    in_time(async {
        while line.in_use() > count {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    assert_eq!(line.in_use(), count);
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
