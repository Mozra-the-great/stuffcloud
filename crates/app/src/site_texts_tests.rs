use std::sync::Mutex;

use tracing_subscriber::fmt::MakeWriter;

use super::*;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(data);
        Ok(data.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl MakeWriter<'_> for Log {
    type Writer = Self;

    fn make_writer(&self) -> Self {
        self.clone()
    }
}

/// One that only takes a while says nothing, and one that hangs says so once and is waited for all the same.
#[tokio::test]
async fn a_rendering_that_hangs_is_in_the_log() {
    let log = Log::default();
    let _capture = tracing::subscriber::set_default(crate::telemetry::subscriber(
        crate::config::LogLevel::Info,
        crate::config::LogFormat::Text,
        log.clone(),
    ));
    let work = |time| async move {
        tokio::time::sleep(time).await;
        7
    };
    let lines = || {
        let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
        text.matches("takes far too long").count()
    };
    assert_eq!(
        watched(1, Duration::from_mins(1), work(Duration::ZERO)).await,
        7
    );
    assert_eq!(lines(), 0);
    let slow = Duration::from_millis(50);
    assert_eq!(watched(1, Duration::from_millis(1), work(slow)).await, 7);
    assert_eq!(lines(), 1);
}

/// Whoever has an edit link hears nothing about the account behind the text.
#[test]
fn an_answer_to_a_link_says_nothing_of_the_owner() {
    let secret = "the account has 3 of 3 sites";
    for (kind, told) in [
        (
            ProblemKind::LimitReached,
            "the site of the text has no room for this much. Whoever gave you the edit link can change that",
        ),
        (
            ProblemKind::Forbidden,
            "the text cannot be changed at the moment. Whoever gave you the edit link can change that",
        ),
    ] {
        assert_eq!(
            for_link(Problem::with_detail(kind, secret)),
            Problem::with_detail(kind, told)
        );
    }
    // The account was disabled, or the site deleted, meanwhile: the same answer as for a link that never opened anything.
    for kind in [ProblemKind::InvalidCredentials, ProblemKind::NotFound] {
        assert_eq!(
            for_link(Problem::with_detail(kind, secret)),
            edit_link_refused()
        );
    }
    // The others are about the text, or about the server.
    let conflict = Problem::with_detail(ProblemKind::Conflict, "a text is being published");
    assert_eq!(for_link(conflict.clone()), conflict);
}
