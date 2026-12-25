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

/// Lets the account hold a place for `time` that ends at `now`.
async fn hold(answers: &TextAnswers, user_id: i64, time: Duration, now: Instant) {
    let mut place = answers.begin(user_id, usual(), Shares::ONE).await.unwrap();
    place.since = now.checked_sub(time).unwrap();
    place.count(now);
    // Its drop would count it a second time.
    let before = *answers.held.lock().unwrap().get(&user_id).unwrap();
    drop(place);
    let _again = answers.held.lock().unwrap().insert(user_id, before);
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

    // One that ends in time is enough.
    let waiting = tokio::spawn({
        let answers = Arc::clone(&answers);
        async move { answers.begin(5, usual(), Shares::ONE).await.is_ok() }
    });
    tokio::time::sleep(Duration::from_millis(20)).await;
    drop(first);
    assert!(waiting.await.unwrap());
}

/// The finding: thousands of requests of one account waited at once, and each took memory.
#[tokio::test]
async fn few_requests_of_an_account_wait() {
    let answers = Arc::new(TextAnswers::new(AnswerLimits {
        wait: Duration::from_secs(2),
        ..AnswerLimits::default()
    }));
    let first = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    let wait = |user_id| {
        let answers = Arc::clone(&answers);
        tokio::spawn(async move { answers.begin(user_id, usual(), Shares::ONE).await })
    };
    let waiting: Vec<_> = (0..4).map(|_| wait(1)).collect();
    tokio::time::sleep(Duration::from_millis(100)).await;
    // The fifth is told at once why there is no place.
    let began = Instant::now();
    let refused = no_place(&answers, 1).await;
    assert!(began.elapsed() < SECOND);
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
    let now = Instant::now();
    hold(&answers, 1, 30 * SECOND, now).await;
    // The reserve is used up, and nothing more.
    assert_eq!(answers.pause(1, usual(), now), Duration::ZERO);
    // One answer may go beyond it, and is paid back in full.
    hold(&answers, 1, 40 * SECOND, now).await;
    assert_eq!(answers.pause(1, usual(), now), 200 * SECOND);
    assert_eq!(answers.pause(1, usual(), now + 199 * SECOND), SECOND);
    assert_eq!(
        answers.pause(1, usual(), now + 200 * SECOND),
        Duration::ZERO
    );
    assert_eq!(
        answers.pause(2, usual(), now),
        Duration::ZERO,
        "somebody else"
    );
    let refused = answers.begin(1, usual(), Shares::ONE).await.unwrap_err();
    let said = refused.body().detail.unwrap();
    assert!(said.contains("took its answers with a text"), "{said}");
    assert!(answers.begin(2, usual(), Shares::ONE).await.is_ok());

    // It is forgotten when nothing of it counts any more.
    let _none = answers.held.lock().unwrap().remove(&2);
    answers.sweep(now + 349 * SECOND);
    assert_eq!(answers.held.lock().unwrap().len(), 1);
    answers.sweep(now + 350 * SECOND);
    assert_eq!(answers.held.lock().unwrap().len(), 0);
}

#[tokio::test]
async fn a_quick_answer_counts_a_little() {
    let answers = TextAnswers::new(quick());
    drop(answers.begin(1, usual(), Shares::ONE).await.unwrap());
    let held = *answers.held.lock().unwrap().get(&1).unwrap();
    assert_eq!(held.time, SECOND / 4);
    // The next one comes on top of it.
    let place = answers.begin(1, usual(), Shares::ONE).await.unwrap();
    place.count(held.at);
    let both = answers.held.lock().unwrap().get(&1).unwrap().time;
    assert_eq!(both, SECOND / 2);
}

/// The finding: four accounts that hold a place whenever they get one kept everybody else out for two minutes. Their share is a fifth of
/// the time after the reserve, so of four places less than one is taken by them.
#[tokio::test]
async fn a_few_accounts_do_not_keep_the_places() {
    let answers = TextAnswers::new(quick());
    let start = Instant::now();
    let longest = 10 * SECOND;
    let mut taken = Duration::ZERO;
    for user_id in 1..=4 {
        let mut now = start;
        while now < start + 600 * SECOND {
            let pause = answers.pause(user_id, usual(), now);
            if pause.is_zero() {
                now += longest;
                hold_at(&answers, user_id, longest, now);
                taken += longest;
            } else {
                now += pause;
            }
        }
    }
    let all = 4 * 600 * SECOND;
    assert!(taken < all.mul_f64(0.3), "{taken:?} of {all:?}");
    assert!(taken > all.mul_f64(0.2), "{taken:?} of {all:?}");
}

/// As [`hold`], without a place: all of it is in a time that has not come yet.
fn hold_at(answers: &TextAnswers, user_id: i64, time: Duration, now: Instant) {
    let mut held = answers.held.lock().unwrap();
    let before = held
        .get(&user_id)
        .map_or(Duration::ZERO, |held| held.left(5, now));
    let _before = held.insert(
        user_id,
        Held {
            at: now,
            time: before.saturating_add(time),
        },
    );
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
    let held = *answers.held.lock().unwrap().get(&1).unwrap();
    assert_eq!(held.time, 150 * SECOND);
    let at = now + 30 * SECOND;
    assert_eq!(answers.pause(1, large, at), Duration::ZERO);
    assert_eq!(answers.pause(1, usual(), at), 600 * SECOND);
}
