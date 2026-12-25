//! The pages that stuffcloud writes itself on a site address (`docs/security/hosting.md`, section 6.4).
//!
//! Caddy sends the ones of [`PAGES`] ([`crate::caddy`]), and `edge` those that need a server. They look alike, have
//! no script and hold nothing of the request. English and German are on the same page: nobody asks who reads it.
//! There is no brace in them, because Caddy takes braces for placeholders: styles are attributes.

use std::fmt::Write as _;

use crate::password_form::PASSWORD_FIELD;

/// The path that takes the password of a site.
pub const UNLOCK_PATH: &str = "/.stuffcloud/unlock";

/// What a visitor reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Page {
    /// Heading and text.
    pub english: (&'static str, &'static str),
    /// Heading and text.
    pub german: (&'static str, &'static str),
    /// Links below each text: address, English, German.
    pub links: &'static [(&'static str, &'static str, &'static str)],
    /// Whether the form for the password of the site is below the texts.
    pub asks_password: bool,
}

const REPORT: (&str, &str, &str) = (
    "/.stuffcloud/report",
    "Report this site",
    "Diese Seite melden",
);

/// The answer for every name that is not served here, whatever the reason. No link: it would lead back here.
pub const UNKNOWN: Page = Page {
    english: ("Nothing here", "There is no site at this address."),
    german: (
        "Hier ist nichts",
        "Unter dieser Adresse gibt es keine Seite.",
    ),
    links: &[],
    asks_password: false,
};

/// A site has no such page.
pub const MISSING: Page = Page {
    english: ("Not found", "This site has no such page."),
    german: ("Nicht gefunden", "Diese Seite gibt es hier nicht."),
    links: &[("/", "Start page", "Startseite"), REPORT],
    asks_password: false,
};

/// The script of a service worker was asked for (ADR 0032).
pub const WORKER: Page = Page {
    english: ("Not allowed", "Sites here cannot install a service worker."),
    german: (
        "Nicht erlaubt",
        "Seiten können hier keinen Service Worker einrichten.",
    ),
    links: &[],
    asks_password: false,
};

/// Something failed that is not the fault of the visitor.
pub const ERROR: Page = Page {
    english: ("That did not work", "Please try again later."),
    german: (
        "Das hat nicht geklappt",
        "Bitte später noch einmal versuchen.",
    ),
    links: &[],
    asks_password: false,
};

/// The warning before a public site.
pub const INTERSTITIAL: Page = Page {
    english: (
        "This site was made by a user",
        "It does not belong to the operator of this server, and nobody has checked it. Do not enter passwords or payment details here.",
    ),
    german: (
        "Diese Seite stammt von einem Nutzer",
        "Sie gehört nicht zum Betreiber dieses Servers, und niemand hat sie geprüft. Gib hier keine Passwörter oder Zahlungsdaten ein.",
    ),
    links: &[("", "Continue to the site", "Weiter zur Seite"), REPORT],
    asks_password: false,
};

/// A site with a password, and a visitor who has not given it.
pub const PASSWORD: Page = Page {
    english: (
        "This site has a password",
        "Enter the password that you got for this site.",
    ),
    german: (
        "Diese Seite hat ein Passwort",
        "Gib das Passwort ein, das du für diese Seite bekommen hast.",
    ),
    links: &[],
    asks_password: true,
};

/// The password was wrong.
pub const WRONG_PASSWORD: Page = Page {
    english: ("That was not the password", "Please try again."),
    german: ("Das war nicht das Passwort", "Bitte noch einmal versuchen."),
    ..PASSWORD
};

/// The password was not looked at, because there were too many attempts.
pub const TOO_MANY_ATTEMPTS: Page = Page {
    english: (
        "Too many attempts",
        "Please wait a minute, then enter the password again.",
    ),
    german: (
        "Zu viele Versuche",
        "Bitte eine Minute warten und das Passwort dann noch einmal eingeben.",
    ),
    ..PASSWORD
};

/// The pages that Caddy sends: the name of the snippet, the status, the page.
pub const PAGES: [(&str, &str, Page); 5] = [
    ("unknown", "404", UNKNOWN),
    ("missing", "404", MISSING),
    ("worker", "403", WORKER),
    ("error", "{err.status_code}", ERROR),
    ("interstitial", "200", INTERSTITIAL),
];

impl Page {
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
        if !self.asks_password {
            return String::new();
        }
        format!(
            "<form method=\"post\" action=\"{UNLOCK_PATH}\">
<p><label for=\"password\">Password / <span lang=\"de\">Passwort</span></label><br>
<input id=\"password\" name=\"{PASSWORD_FIELD}\" type=\"password\" autocomplete=\"current-password\" required autofocus style=\"font: inherit; width: 100%; box-sizing: border-box; padding: 0.5rem\"></p>
<p><button style=\"font: inherit; padding: 0.5rem 1.5rem\">Open / <span lang=\"de\">Öffnen</span></button></p>
</form>
"
        )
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
        for page in [PASSWORD, WRONG_PASSWORD, TOO_MANY_ATTEMPTS] {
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
            (TOO_MANY_ATTEMPTS, "Too many attempts", "Zu viele Versuche"),
        ] {
            assert_eq!((page.english.0, page.german.0), (english, german));
            let html = page.html();
            for text in [page.english.1, page.german.1] {
                assert!(html.contains(&format!("<p>{text}</p>")), "{text}");
            }
        }
    }

    #[test]
    fn no_page_has_a_brace_or_a_script() {
        for page in [
            UNKNOWN,
            MISSING,
            WORKER,
            ERROR,
            INTERSTITIAL,
            PASSWORD,
            WRONG_PASSWORD,
            TOO_MANY_ATTEMPTS,
        ] {
            let html = page.html();
            assert!(!html.contains(['{', '}']) && !html.contains("<script"));
        }
    }
}
