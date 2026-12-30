//! The pages that stuffcloud writes itself on a site address (`docs/security/hosting.md`, section 6.4).
//!
//! Caddy sends the ones of [`PAGES`] ([`crate::caddy`]), and `edge` those that need a server. They look alike, have
//! no script and hold nothing of the request. English and German are on the same page: nobody asks who reads it.
//! There is no brace in them, because Caddy takes braces for placeholders: styles are attributes.

use std::fmt::Write as _;

use crate::password_form::PASSWORD_FIELD;
use crate::read_once::{CONFIRM_FIELD, VIEW_PATH};
use crate::site_report::{MAX_NOTE_UNITS, NOTE_FIELD, REASON_FIELD, REPORT_PATH, Reason};

/// The path that takes the password of a site.
pub const UNLOCK_PATH: &str = "/.stuffcloud/unlock";

/// What a visitor can send from a page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Form {
    /// Nothing.
    None,
    /// The password of the site.
    Password,
    /// That the text is to be shown now, once.
    ReadOnce,
    /// What is wrong with the site.
    Report,
}

/// What a visitor reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page<'a> {
    /// Heading and text.
    pub english: (&'static str, &'a str),
    /// Heading and text.
    pub german: (&'static str, &'a str),
    /// Links below each text: address, English, German.
    pub links: &'static [(&'static str, &'static str, &'static str)],
    /// The form below the texts.
    pub form: Form,
}

const REPORT: (&str, &str, &str) = (REPORT_PATH, "Report this site", "Diese Seite melden");

/// The answer for every name that is not served here, whatever the reason. No link: it would lead back here.
pub const UNKNOWN: Page<'static> = Page {
    english: ("Nothing here", "There is no site at this address."),
    german: (
        "Hier ist nichts",
        "Unter dieser Adresse gibt es keine Seite.",
    ),
    links: &[],
    form: Form::None,
};

/// A site has no such page.
pub const MISSING: Page<'static> = Page {
    english: ("Not found", "This site has no such page."),
    german: ("Nicht gefunden", "Diese Seite gibt es hier nicht."),
    links: &[("/", "Start page", "Startseite"), REPORT],
    form: Form::None,
};

/// The script of a service worker was asked for (ADR 0032).
pub const WORKER: Page<'static> = Page {
    english: ("Not allowed", "Sites here cannot install a service worker."),
    german: (
        "Nicht erlaubt",
        "Seiten können hier keinen Service Worker einrichten.",
    ),
    links: &[],
    form: Form::None,
};

/// Something failed that is not the fault of the visitor.
pub const ERROR: Page<'static> = Page {
    english: ("That did not work", "Please try again later."),
    german: (
        "Das hat nicht geklappt",
        "Bitte später noch einmal versuchen.",
    ),
    links: &[],
    form: Form::None,
};

/// The warning before a public site.
pub const INTERSTITIAL: Page<'static> = Page {
    english: (
        "This site was made by a user",
        "It does not belong to the operator of this server, and nobody has checked it. Do not enter passwords or payment details here.",
    ),
    german: (
        "Diese Seite stammt von einem Nutzer",
        "Sie gehört nicht zum Betreiber dieses Servers, und niemand hat sie geprüft. Gib hier keine Passwörter oder Zahlungsdaten ein.",
    ),
    links: &[("", "Continue to the site", "Weiter zur Seite"), REPORT],
    form: Form::None,
};

/// A site with a password, and a visitor who has not given it.
pub const PASSWORD: Page<'static> = Page {
    english: (
        "This site has a password",
        "Enter the password that you got for this site.",
    ),
    german: (
        "Diese Seite hat ein Passwort",
        "Gib das Passwort ein, das du für diese Seite bekommen hast.",
    ),
    links: &[REPORT],
    form: Form::Password,
};

/// The password was wrong.
pub const WRONG_PASSWORD: Page<'static> = Page {
    english: ("That was not the password", "Please try again."),
    german: ("Das war nicht das Passwort", "Bitte noch einmal versuchen."),
    ..PASSWORD
};

/// How long to wait before the next password, in English and German.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitTexts(String, String);

impl WaitTexts {
    /// For `seconds`, from a minute on in minutes, rounded up.
    #[must_use]
    pub fn new(seconds: u64) -> Self {
        let (number, english, german) = match seconds {
            0..=1 => (1, "second", "Sekunde"),
            2..=59 => (seconds, "seconds", "Sekunden"),
            60 => (1, "minute", "Minute"),
            _ => (seconds.div_ceil(60), "minutes", "Minuten"),
        };
        Self(
            format!("Please wait {number} {english}, then enter the password again."),
            format!("Bitte {number} {german} warten und das Passwort dann noch einmal eingeben."),
        )
    }

    /// The page for a password that was not looked at, because there were too many attempts.
    #[must_use]
    pub fn page(&self) -> Page<'_> {
        Page {
            english: ("Too many attempts", &self.0),
            german: ("Zu viele Versuche", &self.1),
            ..PASSWORD
        }
    }
}

/// A text that can be read once, before anybody has. It says what is lost, because nobody can bring it back.
pub const READ_ONCE: Page<'static> = Page {
    english: (
        "This text can be read once",
        "Whoever opens it now is the only one who can: after that this address shows it to nobody any more, not even to you. That is also so when the connection breaks before all of it has arrived.",
    ),
    german: (
        "Dieser Text lässt sich einmal lesen",
        "Wer ihn jetzt öffnet, ist der Einzige: Danach zeigt diese Adresse ihn niemandem mehr, auch dir nicht. Das gilt auch, wenn die Verbindung abbricht, bevor er ganz angekommen ist.",
    ),
    links: &[REPORT],
    form: Form::ReadOnce,
};

/// The same text afterwards, until its site ends.
pub const ALREADY_READ: Page<'static> = Page {
    english: (
        "This text has been opened already",
        "It could be read once. If it was not you who opened it, tell the person who gave you this address.",
    ),
    german: (
        "Dieser Text wurde schon geöffnet",
        "Er ließ sich einmal lesen. Wenn nicht du ihn geöffnet hast, sag es der Person, von der du diese Adresse hast.",
    ),
    links: &[REPORT],
    form: Form::None,
};

/// The same text while nobody knows whether somebody has read it (ADR 0074, decision 12). It does not say that it was opened, and promises nothing.
pub const LOCKED: Page<'static> = Page {
    english: (
        "This text is locked at the moment",
        "Please ask the person who sent it to you.",
    ),
    german: (
        "Dieser Text ist gerade gesperrt",
        "Bitte frag die Person, die ihn dir geschickt hat.",
    ),
    links: &[REPORT],
    form: Form::None,
};

/// The page on which a visitor can report the site. It is the same for every address, whatever is there.
pub const REPORT_SITE: Page<'static> = Page {
    english: (
        "Report this site",
        "The operator of this server reads your report. Nobody can answer you, so please do not write anything about yourself. The site itself may be able to see what you enter here.",
    ),
    german: (
        "Diese Seite melden",
        "Der Betreiber dieses Servers liest deine Meldung. Niemand kann dir antworten, schreib also bitte nichts über dich selbst. Die Seite selbst kann unter Umständen sehen, was du hier eingibst.",
    ),
    links: &[],
    form: Form::Report,
};

/// The report is on the disk.
pub const REPORTED: Page<'static> = Page {
    english: (
        "Thank you",
        "Your report has been saved. The operator of this server will look at it.",
    ),
    german: (
        "Danke",
        "Deine Meldung ist gespeichert. Der Betreiber dieses Servers sieht sie sich an.",
    ),
    links: &[],
    form: Form::None,
};

/// There were too many reports, from this visitor or about this site. The page does not say which. The time to wait next to it can: whoever reports
/// something for the first time and has to wait learns that this site was reported often just now. Any refusal tells that, however round the time is.
pub const TOO_MANY_REPORTS: Page<'static> = Page {
    english: (
        "Your report was not saved",
        "There were too many reports in a short time. Please try again later.",
    ),
    german: (
        "Deine Meldung wurde nicht gespeichert",
        "Es gab zu viele Meldungen in kurzer Zeit. Bitte später noch einmal versuchen.",
    ),
    links: &[],
    form: Form::None,
};

/// The report could not be saved.
pub const NOT_REPORTED: Page<'static> = Page {
    english: (
        "Your report was not saved",
        "Something is wrong with this server. Please try again later.",
    ),
    german: (
        "Deine Meldung wurde nicht gespeichert",
        "Mit diesem Server stimmt etwas nicht. Bitte später noch einmal versuchen.",
    ),
    links: &[],
    form: Form::None,
};

/// The pages that Caddy sends: the name of the snippet, the status, the page.
pub const PAGES: [(&str, &str, Page<'static>); 5] = [
    ("unknown", "404", UNKNOWN),
    ("missing", "404", MISSING),
    ("worker", "403", WORKER),
    ("error", "{err.status_code}", ERROR),
    ("interstitial", "200", INTERSTITIAL),
];

/// The form of [`REPORT_SITE`]. A browser asks for a reason before it sends anything.
fn report_form() -> String {
    let mut reasons = String::new();
    for reason in Reason::ALL {
        let (name, (english, german)) = (reason.as_str(), reason.labels());
        // Writing to a `String` cannot fail.
        let _ = writeln!(
            reasons,
            "<p><label style=\"display: block; padding: 0.5rem 0\"><input type=\"radio\" name=\"{REASON_FIELD}\" value=\"{name}\" required> {english} / <span lang=\"de\">{german}</span></label></p>"
        );
    }
    format!(
        "<form method=\"post\" action=\"{REPORT_PATH}\">
<fieldset>
<legend>What is wrong with this site? / <span lang=\"de\">Was stimmt mit dieser Seite nicht?</span></legend>
{reasons}</fieldset>
<p><label for=\"note\">More about it, if you like / <span lang=\"de\">Mehr dazu, wenn du magst</span></label><br>
<textarea id=\"note\" name=\"{NOTE_FIELD}\" rows=\"6\" maxlength=\"{MAX_NOTE_UNITS}\" autocomplete=\"off\" style=\"font: inherit; width: 100%; box-sizing: border-box; padding: 0.5rem\"></textarea></p>
<p><button style=\"font: inherit; padding: 0.5rem 1.5rem\">Send the report / <span lang=\"de\">Meldung senden</span></button></p>
</form>
"
    )
}

impl Page<'_> {
    fn section(&self, german: bool) -> String {
        let (heading, text) = if german { self.german } else { self.english };
        let level = if german { "h2" } else { "h1" };
        let mut html = format!(
            "<section{}>\n<{level}>{heading}</{level}>\n<p>{text}</p>\n",
            if german { " lang=\"de\"" } else { "" }
        );
        for (address, link_english, link_german) in self.links {
            let link = if german { link_german } else { link_english };
            // Writing to a `String` cannot fail.
            let _ = writeln!(html, "<p><a href=\"{address}\">{link}</a></p>");
        }
        html.push_str("</section>\n");
        html
    }

    fn form(&self) -> String {
        match self.form {
            Form::None => String::new(),
            Form::Password => format!(
                "<form method=\"post\" action=\"{UNLOCK_PATH}\">
<p><label for=\"password\">Password / <span lang=\"de\">Passwort</span></label><br>
<input id=\"password\" name=\"{PASSWORD_FIELD}\" type=\"password\" autocomplete=\"current-password\" required autofocus style=\"font: inherit; width: 100%; box-sizing: border-box; padding: 0.5rem\"></p>
<p><button style=\"font: inherit; padding: 0.5rem 1.5rem\">Open / <span lang=\"de\">Öffnen</span></button></p>
</form>
"
            ),
            Form::ReadOnce => {
                let (name, value) = CONFIRM_FIELD;
                // No `autofocus`: a key that somebody presses by chance must not open it.
                format!(
                    "<form method=\"post\" action=\"{VIEW_PATH}\">
<p><button name=\"{name}\" value=\"{value}\" style=\"font: inherit; padding: 0.5rem 1.5rem\">Read the text now / <span lang=\"de\">Text jetzt lesen</span></button></p>
</form>
"
                )
            }
            Form::Report => report_form(),
        }
    }

    /// The document, without a line feed at the end.
    #[must_use]
    pub fn html(&self) -> String {
        format!(
            "<!DOCTYPE html>
<html lang=\"en\">
<head>
<meta charset=\"utf-8\">
<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
<meta name=\"color-scheme\" content=\"light dark\">
<title>{}</title>
</head>
<body style=\"font: 1.125rem/1.6 system-ui, sans-serif; max-width: 36rem; margin: 4rem auto; padding: 0 1.5rem\">
<main>
{}{}{}</main>
</body>
</html>",
            self.english.0,
            self.section(false),
            self.section(true),
            self.form(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pages_about_the_password_have_the_form() {
        let form = "<form method=\"post\" action=\"/.stuffcloud/unlock\">";
        let wait = WaitTexts::new(1);
        for page in [PASSWORD, WRONG_PASSWORD, wait.page()] {
            let html = page.html();
            assert_eq!(html.matches(form).count(), 1);
            assert_eq!(html.matches("<input ").count(), 1);
            assert!(html.contains(" name=\"password\" type=\"password\" "));
        }
        for (_, _, page) in PAGES {
            assert!(!page.html().contains("<form"));
        }
    }

    #[test]
    fn only_the_page_before_the_text_has_the_button_that_opens_it() {
        let html = READ_ONCE.html();
        assert_eq!(html.matches("<form ").count(), 1);
        assert!(html.contains("<form method=\"post\" action=\"/.stuffcloud/view\">"));
        assert!(html.contains("<button name=\"read\" value=\"once\" "));
        assert!(!html.contains("<input") && !html.contains("autofocus"));
        for page in [ALREADY_READ, LOCKED] {
            assert!(!page.html().contains("<form"));
        }
    }

    #[test]
    fn every_page_of_a_site_leads_to_the_form_for_reports() {
        let wait = WaitTexts::new(1);
        let link = "<p><a href=\"/.stuffcloud/report\">";
        for page in [
            MISSING,
            INTERSTITIAL,
            PASSWORD,
            WRONG_PASSWORD,
            wait.page(),
            READ_ONCE,
            ALREADY_READ,
            LOCKED,
        ] {
            let html = page.html();
            assert!(html.contains(&format!("{link}Report this site</a></p>")));
            assert!(html.contains(&format!("{link}Diese Seite melden</a></p>")));
        }
        // Where there is no site there is nothing to report.
        for page in [UNKNOWN, WORKER, ERROR, REPORT_SITE, REPORTED] {
            assert!(!page.html().contains(link));
        }
    }

    #[test]
    fn the_form_for_reports_has_every_reason_and_a_note() {
        let html = REPORT_SITE.html();
        assert_eq!(html.matches("<form ").count(), 1);
        assert!(html.contains("<form method=\"post\" action=\"/.stuffcloud/report\">"));
        assert_eq!(
            html.matches("<input type=\"radio\" name=\"reason\" ")
                .count(),
            5
        );
        for reason in Reason::ALL {
            let (english, german) = reason.labels();
            assert!(html.contains(&format!(
                "value=\"{}\" required> {english} / <span lang=\"de\">{german}</span></label></p>\n",
                reason.as_str()
            )));
        }
        assert!(html.contains("<label for=\"note\">"));
        assert!(
            html.contains("<textarea id=\"note\" name=\"note\" rows=\"6\" maxlength=\"1000\" ")
        );
        assert!(html.contains("<legend>") && !html.contains("autofocus"));
        for page in [REPORTED, TOO_MANY_REPORTS, NOT_REPORTED] {
            assert!(!page.html().contains("<form"));
        }
    }

    #[test]
    fn a_page_says_the_same_in_both_languages() {
        let html = MISSING.html();
        assert!(html.contains("<title>Not found</title>"));
        assert!(html.contains("<section>\n<h1>Not found</h1>"));
        assert!(html.contains("<section lang=\"de\">\n<h2>Nicht gefunden</h2>"));
        assert!(html.contains("<p><a href=\"/\">Start page</a></p>"));
        assert!(html.contains("<p><a href=\"/\">Startseite</a></p>"));
        assert!(html.ends_with("</html>"));
    }

    #[test]
    fn every_page_has_its_own_texts_in_both_languages() {
        let wait = WaitTexts::new(1);
        for (page, english, german) in [
            (UNKNOWN, "Nothing here", "Hier ist nichts"),
            (MISSING, "Not found", "Nicht gefunden"),
            (WORKER, "Not allowed", "Nicht erlaubt"),
            (ERROR, "That did not work", "Das hat nicht geklappt"),
            (
                INTERSTITIAL,
                "This site was made by a user",
                "Diese Seite stammt von einem Nutzer",
            ),
            (
                PASSWORD,
                "This site has a password",
                "Diese Seite hat ein Passwort",
            ),
            (
                WRONG_PASSWORD,
                "That was not the password",
                "Das war nicht das Passwort",
            ),
            (wait.page(), "Too many attempts", "Zu viele Versuche"),
            (
                READ_ONCE,
                "This text can be read once",
                "Dieser Text lässt sich einmal lesen",
            ),
            (
                ALREADY_READ,
                "This text has been opened already",
                "Dieser Text wurde schon geöffnet",
            ),
            (
                LOCKED,
                "This text is locked at the moment",
                "Dieser Text ist gerade gesperrt",
            ),
            (REPORT_SITE, "Report this site", "Diese Seite melden"),
            (REPORTED, "Thank you", "Danke"),
            (
                TOO_MANY_REPORTS,
                "Your report was not saved",
                "Deine Meldung wurde nicht gespeichert",
            ),
            (
                NOT_REPORTED,
                "Your report was not saved",
                "Deine Meldung wurde nicht gespeichert",
            ),
        ] {
            assert_eq!((page.english.0, page.german.0), (english, german));
            let html = page.html();
            for text in [page.english.1, page.german.1] {
                assert!(html.contains(&format!("<p>{text}</p>")), "{text}");
            }
        }
    }

    #[test]
    fn the_page_says_how_long_to_wait() {
        for (seconds, english, german) in [
            (0, "1 second,", "1 Sekunde "),
            (1, "1 second,", "1 Sekunde "),
            (2, "2 seconds,", "2 Sekunden "),
            (59, "59 seconds,", "59 Sekunden "),
            (60, "1 minute,", "1 Minute "),
            (61, "2 minutes,", "2 Minuten "),
            (120, "2 minutes,", "2 Minuten "),
            (599, "10 minutes,", "10 Minuten "),
            (600, "10 minutes,", "10 Minuten "),
        ] {
            let html = WaitTexts::new(seconds).page().html();
            assert!(
                html.contains(&format!("<p>Please wait {english} then ")),
                "{html}"
            );
            assert!(
                html.contains(&format!("<p>Bitte {german}warten ")),
                "{html}"
            );
        }
    }

    #[test]
    fn no_page_has_a_brace_or_a_script() {
        let wait = WaitTexts::new(1);
        for page in [
            UNKNOWN,
            MISSING,
            WORKER,
            ERROR,
            INTERSTITIAL,
            PASSWORD,
            WRONG_PASSWORD,
            wait.page(),
            READ_ONCE,
            ALREADY_READ,
            LOCKED,
            REPORT_SITE,
            REPORTED,
            TOO_MANY_REPORTS,
            NOT_REPORTED,
        ] {
            let html = page.html();
            assert!(!html.contains(['{', '}']) && !html.contains("<script"));
        }
    }
}
