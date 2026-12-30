//! What the optional mailer says and when it gives up (A-10, ADR 0015).
//!
//! - [`Language`]: the two languages of the mails (German and English).
//! - [`ResetMailRequest`]: the request document of `POST /api/v1/auth/password-reset/request`.
//! - [`ResetMail`]: the password reset mail, rendered as plain text in either language. There is
//!   no HTML part, no image and no tracking link: the only link is the reset link, and the
//!   text says in words what it does. Every value that goes into the text comes from the
//!   server (login name, app address, link), never from the request.
//! - [`FailureMail`]: the notice to the owner of an account whose second factor is being guessed
//!   (wrong codes in a row, #283), in both languages in one mail because an account has no
//!   language of its own. It holds no secret, no code, no token, no action link and no address of
//!   the sender of the codes (the server stores none). The app address stands in the text as plain
//!   words, which a mail client may show as a link: it is the operator's own origin.
//! - [`ChangeMail`]: the notice to the owner that a way to log in to their account changed
//!   (ADR 0040), in both languages too: what changed, when, and what to do if it was somebody else.
//!   Nothing in it acts, and nothing in it is more than the owner needs to recognise their own change.
//! - [`DeletedMail`]: the last mail to the owner of a deleted account (ADR 0045), in both languages. It says
//!   that it is done and holds nothing else: no way back, no link that acts.
//! - [`HostingMail`]: tells the owner of sites that they go offline, because the account may not host them any more (#525,
//!   ADR 0078), in both languages. It says how many and when, and no address of a site.
//! - [`FactorMail`]: reminds somebody that their account needs a second factor and is locked after a time (#566, ADR 0080), in both
//!   languages. It names no link to act on: a mail that asks to log in through a link is what a phishing mail looks like.
//! - [`retry_delay`]: the back-off between delivery attempts. A mail carries a one-time reset
//!   token, so the attempts stop well before the token expires.
//!
//! Nothing here sends anything; `mail` and `app` do that.

use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::account::MAX_IDENTIFIER_LEN;
use crate::body::Action;
use crate::field::{FieldError, FieldErrorCode, JsonPointer};
use crate::second_factor::{FREE_FAILURES, FailureAlert, LOCK_AFTER_FAILURES};
use crate::sign_in_change::SignInChange;

/// The language of a mail.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Language {
    /// English (the default).
    #[default]
    En,
    /// German.
    De,
}

impl Language {
    /// The language tag in documents and messages.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::De => "de",
        }
    }
}

/// `POST /api/v1/auth/password-reset/request`: ask for a reset link by e-mail.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[cfg_attr(feature = "openapi", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct ResetMailRequest {
    /// The login name or the e-mail address of the account.
    #[cfg_attr(feature = "openapi", schema(example = "alice"))]
    pub login: String,
    /// The language of the mail (`en` when absent).
    #[serde(default)]
    pub language: Option<Language>,
}

impl ResetMailRequest {
    /// The language of the mail, with the default applied.
    #[must_use]
    pub fn language(&self) -> Language {
        self.language.unwrap_or_default()
    }
}

impl Action for ResetMailRequest {
    const REQUIRED: &'static [&'static str] = &["login"];
    const OPTIONAL: &'static [&'static str] = &["language"];

    fn validate(&self) -> Vec<FieldError> {
        let length = self.login.len();
        if length == 0 || length > MAX_IDENTIFIER_LEN {
            vec![FieldError::new(
                JsonPointer::root().key("login"),
                FieldErrorCode::InvalidValue,
                format!("login must have 1 to {MAX_IDENTIFIER_LEN} bytes, not {length}"),
            )]
        } else {
            Vec::new()
        }
    }
}

/// A rendered mail: one line of subject and the plain text body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The subject (one line, no control character).
    pub subject: String,
    /// The body, plain text with `\n` line ends.
    pub text: String,
}

/// The password reset mail.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResetMail<'a> {
    /// The language of the text.
    pub language: Language,
    /// The app address, so a person with several instances knows which one wrote.
    pub app: &'a str,
    /// The login name of the account.
    pub login: &'a str,
    /// The reset link with its token.
    pub link: &'a str,
    /// How long the link works, in minutes.
    pub valid_minutes: i64,
}

impl ResetMail<'_> {
    /// The subject and the text of the mail.
    #[must_use]
    pub fn render(&self) -> Rendered {
        match self.language {
            Language::En => Rendered {
                subject: "stuffcloud: reset your password".to_owned(),
                text: format!(
                    "Hello {login},\n\
                     \n\
                     someone asked to reset the password of the account \"{login}\" on\n\
                     {app}.\n\
                     \n\
                     To choose a new password, open this link within {minutes} minutes.\n\
                     It works once:\n\
                     \n\
                     {link}\n\
                     \n\
                     If you did not ask for this, ignore this message: your password stays\n\
                     as it is, and nobody can use the link without this message.\n\
                     \n\
                     -- \n\
                     stuffcloud on {app}\n",
                    login = self.login,
                    app = self.app,
                    link = self.link,
                    minutes = self.valid_minutes,
                ),
            },
            Language::De => Rendered {
                subject: "stuffcloud: Passwort zur\u{fc}cksetzen".to_owned(),
                text: format!(
                    "Hallo {login},\n\
                     \n\
                     jemand hat darum gebeten, das Passwort des Kontos \"{login}\" auf\n\
                     {app} zur\u{fc}ckzusetzen.\n\
                     \n\
                     Um ein neues Passwort zu w\u{e4}hlen, \u{f6}ffne diesen Link innerhalb von\n\
                     {minutes} Minuten. Er funktioniert nur einmal:\n\
                     \n\
                     {link}\n\
                     \n\
                     Wenn du das nicht angefordert hast, ignoriere diese Nachricht: Dein\n\
                     Passwort bleibt, wie es ist, und ohne diese Nachricht kann niemand den\n\
                     Link benutzen.\n\
                     \n\
                     -- \n\
                     stuffcloud auf {app}\n",
                    login = self.login,
                    app = self.app,
                    link = self.link,
                    minutes = self.valid_minutes,
                ),
            },
        }
    }
}

/// The notice that wrong second-factor codes were given for an account: somebody knew the
/// password and kept guessing the code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FailureMail<'a> {
    /// What happened.
    pub alert: FailureAlert,
    /// The app address, so a person with several instances knows which one wrote.
    pub app: &'a str,
    /// The login name of the account.
    pub login: &'a str,
}

impl FailureMail<'_> {
    /// How many wrong codes in a row the alert is about.
    const fn failures(&self) -> u32 {
        match self.alert {
            FailureAlert::Paused => FREE_FAILURES.saturating_add(1),
            FailureAlert::Locked => LOCK_AFTER_FAILURES,
        }
    }

    /// The subject and the text in one language.
    #[must_use]
    pub fn render(&self, language: Language) -> Rendered {
        let failures = self.failures();
        let (subject, lead, outcome, advice) = match (language, self.alert) {
            (Language::En, FailureAlert::Paused) => (
                "stuffcloud: wrong codes for your second factor",
                format!(
                    "someone signed in to the account \"{login}\" on\n{app}\nwith the right password and then gave {failures} wrong codes for the second factor.",
                    login = self.login,
                    app = self.app,
                ),
                "Further codes of the authenticator app are paused for a while after every wrong one. A recovery code still works.",
                "If that was you (for example an app with a wrong clock), wait or use a recovery code. If it was not, somebody knows your password: change it now.",
            ),
            (Language::En, FailureAlert::Locked) => (
                "stuffcloud: your second factor is locked",
                format!(
                    "someone signed in to the account \"{login}\" on\n{app}\nwith the right password and then gave {failures} wrong codes in a row for the second factor.",
                    login = self.login,
                    app = self.app,
                ),
                "The authenticator app is locked for signing in until a recovery code is used. The operator of this instance can reset the second factor too.",
                "If that was you, sign in with a recovery code. If it was not, somebody knows your password: change it now.",
            ),
            (Language::De, FailureAlert::Paused) => (
                "stuffcloud: falsche Codes f\u{fc}r deinen zweiten Faktor",
                format!(
                    "jemand hat sich mit dem richtigen Passwort beim Konto \"{login}\" auf\n{app}\nangemeldet und dann {failures} falsche Codes f\u{fc}r den zweiten Faktor eingegeben.",
                    login = self.login,
                    app = self.app,
                ),
                "Weitere Codes der Authenticator-App werden nach jedem falschen eine Weile nicht gepr\u{fc}ft. Ein Wiederherstellungscode funktioniert weiter.",
                "Warst du das (zum Beispiel mit einer falsch gehenden Uhr in der App), warte oder nimm einen Wiederherstellungscode. Warst du es nicht, kennt jemand dein Passwort: \u{e4}ndere es jetzt.",
            ),
            (Language::De, FailureAlert::Locked) => (
                "stuffcloud: dein zweiter Faktor ist gesperrt",
                format!(
                    "jemand hat sich mit dem richtigen Passwort beim Konto \"{login}\" auf\n{app}\nangemeldet und dann {failures} falsche Codes hintereinander f\u{fc}r den zweiten Faktor eingegeben.",
                    login = self.login,
                    app = self.app,
                ),
                "Die Authenticator-App ist f\u{fc}r die Anmeldung gesperrt, bis ein Wiederherstellungscode benutzt wird. Der Betreiber dieser Instanz kann den zweiten Faktor auch zur\u{fc}cksetzen.",
                "Warst du das, melde dich mit einem Wiederherstellungscode an. Warst du es nicht, kennt jemand dein Passwort: \u{e4}ndere es jetzt.",
            ),
        };
        let (greeting, signature) = match language {
            Language::En => ("Hello", "stuffcloud on"),
            Language::De => ("Hallo", "stuffcloud auf"),
        };
        Rendered {
            subject: subject.to_owned(),
            text: format!(
                "{greeting} {login},\n\n{lead}\n\n{outcome}\n\n{advice}\n\n-- \n{signature} {app}\n",
                login = self.login,
                app = self.app,
            ),
        }
    }

    /// The mail in both languages, English first: the subjects joined by ` / `, the texts
    /// separated by a line.
    #[must_use]
    pub fn render_bilingual(&self) -> Rendered {
        both(&self.render(Language::En), &self.render(Language::De))
    }
}

/// One mail out of the two languages.
fn both(english: &Rendered, german: &Rendered) -> Rendered {
    Rendered {
        subject: format!("{} / {}", english.subject, german.subject),
        text: format!("{}\n==========\n\n{}", english.text, german.text),
    }
}

/// The notice that a way to log in to an account changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChangeMail<'a> {
    /// What changed.
    pub change: SignInChange,
    /// When, as text in UTC (the mail can arrive much later).
    pub at: &'a str,
    /// Whether further changes of this kind are not mailed for a while.
    pub last: bool,
    /// The app address, so a person with several instances knows which one wrote.
    pub app: &'a str,
    /// The login name of the account.
    pub login: &'a str,
}

impl ChangeMail<'_> {
    /// What changed, as the subject and as a sentence.
    const fn words(&self, language: Language) -> (&'static str, &'static str) {
        match (language, self.change) {
            (Language::En, SignInChange::PasskeyAdded) => (
                "a passkey was added",
                "A passkey was added. Whoever holds it can sign in without the password.",
            ),
            (Language::En, SignInChange::PasskeyRemoved) => {
                ("a passkey was removed", "A passkey was removed.")
            }
            (Language::En, SignInChange::TotpOn) => (
                "an authenticator app was set up",
                "An authenticator app was set up as the second factor.",
            ),
            (Language::En, SignInChange::TotpOff) => (
                "the authenticator app was turned off",
                "The authenticator app was turned off as the second factor.",
            ),
            (Language::En, SignInChange::RecoveryCodesRenewed) => (
                "the recovery codes were renewed",
                "New recovery codes were made. The old ones no longer work.",
            ),
            (Language::En, SignInChange::PasswordChanged) => {
                ("the password was changed", "The password was changed.")
            }
            (Language::En, SignInChange::PasswordReset) => (
                "the password was reset",
                "A new password was set with a reset link.",
            ),
            (Language::En, SignInChange::SecondFactorReset) => (
                "the second factor was reset",
                "The operator of this instance turned the second factor off and removed every passkey.",
            ),
            (Language::En, SignInChange::ApiTokenCreated) => (
                "an API token was created",
                "An API token was created. It works without your password, also after you change it.",
            ),
            (Language::En, SignInChange::ApiTokenChanged) => (
                "an API token was changed",
                "An API token got a new secret, more rights or a longer life.",
            ),
            (Language::En, SignInChange::ProviderLinked) => (
                "an account of the sign-in provider was linked",
                "An account of the sign-in provider was linked. Whoever has it can sign in without the password.",
            ),
            (Language::En, SignInChange::ProviderUnlinked) => (
                "an account of the sign-in provider was unlinked",
                "An account of the sign-in provider was unlinked.",
            ),
            (_, SignInChange::ProviderOnlyOn) => Self::provider_only(language, true),
            (_, SignInChange::ProviderOnlyOff) => Self::provider_only(language, false),
            (_, SignInChange::ServiceTokenCreated) => Self::service_token(language, true),
            (_, SignInChange::ServiceTokenChanged) => Self::service_token(language, false),
            (Language::De, SignInChange::PasskeyAdded) => (
                "ein Passkey wurde hinzugef\u{fc}gt",
                "Ein Passkey wurde hinzugef\u{fc}gt. Wer ihn hat, kann sich ohne Passwort anmelden.",
            ),
            (Language::De, SignInChange::PasskeyRemoved) => {
                ("ein Passkey wurde entfernt", "Ein Passkey wurde entfernt.")
            }
            (Language::De, SignInChange::TotpOn) => (
                "eine Authenticator-App wurde eingerichtet",
                "Eine Authenticator-App wurde als zweiter Faktor eingerichtet.",
            ),
            (Language::De, SignInChange::TotpOff) => (
                "die Authenticator-App wurde abgeschaltet",
                "Die Authenticator-App wurde als zweiter Faktor abgeschaltet.",
            ),
            (Language::De, SignInChange::RecoveryCodesRenewed) => (
                "die Wiederherstellungscodes wurden erneuert",
                "Es wurden neue Wiederherstellungscodes erzeugt. Die alten funktionieren nicht mehr.",
            ),
            (Language::De, SignInChange::PasswordChanged) => (
                "das Passwort wurde ge\u{e4}ndert",
                "Das Passwort wurde ge\u{e4}ndert.",
            ),
            (Language::De, SignInChange::PasswordReset) => (
                "das Passwort wurde zur\u{fc}ckgesetzt",
                "Mit einem Link zum Zur\u{fc}cksetzen wurde ein neues Passwort gesetzt.",
            ),
            (Language::De, SignInChange::SecondFactorReset) => (
                "der zweite Faktor wurde zur\u{fc}ckgesetzt",
                "Der Betreiber dieser Instanz hat den zweiten Faktor abgeschaltet und alle Passkeys entfernt.",
            ),
            (Language::De, SignInChange::ApiTokenCreated) => (
                "ein API-Token wurde erstellt",
                "Ein API-Token wurde erstellt. Es funktioniert ohne dein Passwort, auch wenn du es \u{e4}nderst.",
            ),
            (Language::De, SignInChange::ApiTokenChanged) => (
                "ein API-Token wurde ge\u{e4}ndert",
                "Ein API-Token bekam ein neues Geheimnis, mehr Rechte oder eine l\u{e4}ngere Laufzeit.",
            ),
            (Language::De, SignInChange::ProviderLinked) => (
                "ein Konto des Anmeldeanbieters wurde verkn\u{fc}pft",
                "Ein Konto des Anmeldeanbieters wurde verkn\u{fc}pft. Wer es hat, kann sich ohne Passwort anmelden.",
            ),
            (Language::De, SignInChange::ProviderUnlinked) => (
                "die Verkn\u{fc}pfung mit dem Anmeldeanbieter wurde entfernt",
                "Die Verkn\u{fc}pfung mit einem Konto des Anmeldeanbieters wurde entfernt.",
            ),
        }
    }

    /// [`Self::words`] about the restriction of the account to the sign-in provider.
    const fn provider_only(language: Language, on: bool) -> (&'static str, &'static str) {
        match (language, on) {
            (Language::En, true) => (
                "you sign in through the sign-in provider only now",
                "An admin restricted your account to the sign-in provider: you sign in through it only. Your password, passkeys, authenticator app and recovery codes were removed, and all sessions ended.",
            ),
            (Language::En, false) => (
                "your account is no longer restricted to the sign-in provider",
                "An admin lifted the restriction of your account to the sign-in provider, and all sessions ended. You still sign in through the provider, and you can set up other ways again.",
            ),
            (Language::De, true) => (
                "die Anmeldung geht nur noch \u{fc}ber den Anmeldeanbieter",
                "Ein Admin hat dein Konto auf den Anmeldeanbieter beschr\u{e4}nkt: Du meldest dich nur noch dort an. Passwort, Passkeys, Authenticator-App und Wiederherstellungscodes wurden entfernt und alle Sitzungen beendet.",
            ),
            (Language::De, false) => (
                "dein Konto ist nicht mehr auf den Anmeldeanbieter beschr\u{e4}nkt",
                "Ein Admin hat die Beschr\u{e4}nkung deines Kontos auf den Anmeldeanbieter aufgehoben und alle Sitzungen beendet. Du meldest dich weiter \u{fc}ber den Anbieter an und kannst andere Wege wieder einrichten.",
            ),
        }
    }

    /// [`Self::words`] about a token of a service account.
    const fn service_token(language: Language, created: bool) -> (&'static str, &'static str) {
        match (language, created) {
            (Language::En, true) => (
                "an API token of a service account was created",
                "An API token of a service account was created with your account.",
            ),
            (Language::En, false) => (
                "an API token of a service account was changed",
                "With your account, an API token of a service account got a new secret, more rights or a longer life,\n\
                 or a higher role of the service account gave it back rights.",
            ),
            (Language::De, true) => (
                "ein API-Token eines Dienstkontos wurde erstellt",
                "Mit deinem Konto wurde ein API-Token eines Dienstkontos erstellt.",
            ),
            (Language::De, false) => (
                "ein API-Token eines Dienstkontos wurde ge\u{e4}ndert",
                "Mit deinem Konto bekam ein API-Token eines Dienstkontos ein neues Geheimnis, mehr Rechte oder eine\n\
                 l\u{e4}ngere Laufzeit, oder eine h\u{f6}here Rolle des Dienstkontos gab ihm Rechte zur\u{fc}ck.",
            ),
        }
    }

    /// What the advice about the own account leaves out: a token of a service account outlives all of it.
    const fn elsewhere(&self, language: Language) -> &'static str {
        match (self.change, language) {
            (
                SignInChange::ServiceTokenCreated | SignInChange::ServiceTokenChanged,
                Language::En,
            ) => {
                "This token belongs to the service account: nothing you do with your own account\n\
                 revokes it. Look at the tokens of the service accounts in the admin area and revoke\n\
                 those you do not know, or ask another admin.\n\n"
            }
            (
                SignInChange::ServiceTokenCreated | SignInChange::ServiceTokenChanged,
                Language::De,
            ) => {
                "Die API-Tokens eines Dienstkontos sind keine deines Kontos: Nichts, was du dort\n\
                 tust, widerruft sie. Sieh sie dir im Admin-Bereich an und widerrufe, was du nicht\n\
                 kennst, oder frage einen anderen Admin.\n\n"
            }
            _ => "",
        }
    }

    /// The subject and the text in one language.
    #[must_use]
    pub fn render(&self, language: Language) -> Rendered {
        let elsewhere = self.elsewhere(language);
        let (subject, sentence) = self.words(language);
        let (login, app, at) = (self.login, self.app, self.at);
        let text = match language {
            Language::En => {
                let last = if self.last {
                    "This is the last mail about a change of this kind for an hour. Your account page\nlists further ones.\n\n"
                } else {
                    ""
                };
                format!(
                    "Hello {login},\n\
                     \n\
                     a way to sign in to the account \"{login}\" on\n\
                     {app}\n\
                     changed on {at}:\n\
                     \n\
                     {sentence}\n\
                     \n\
                     If that was you, there is nothing to do.\n\
                     \n\
                     If it was not, somebody else can use your account. Sign in and\n\
                     - remove every passkey you do not know,\n\
                     - unlink an account of the sign-in provider that is not yours,\n\
                     - turn off an authenticator app that is not yours,\n\
                     - renew the recovery codes,\n\
                     - revoke every API token you do not know (\"Manage API tokens\" on the\n\
                       account page),\n\
                     - change your password and sign out everywhere.\n\
                     A changed password leaves the API tokens as they are; one set with a reset\n\
                     link revokes them all. If you cannot sign in, or are not sure, ask the\n\
                     operator of this instance.\n\
                     \n\
                     {elsewhere}{last}-- \n\
                     stuffcloud on {app}\n"
                )
            }
            Language::De => {
                let last = if self.last {
                    "Das ist f\u{fc}r eine Stunde die letzte Mail \u{fc}ber eine \u{c4}nderung dieser Art. Weitere\nstehen auf deiner Kontoseite.\n\n"
                } else {
                    ""
                };
                format!(
                    "Hallo {login},\n\
                     \n\
                     beim Konto \"{login}\" auf\n\
                     {app}\n\
                     hat sich am {at} ein Weg zur Anmeldung ge\u{e4}ndert:\n\
                     \n\
                     {sentence}\n\
                     \n\
                     Warst du das, ist nichts zu tun.\n\
                     \n\
                     Warst du es nicht, kann jemand anderes dein Konto benutzen. Melde dich an,\n\
                     - entferne jeden Passkey, den du nicht kennst,\n\
                     - entferne eine Verkn\u{fc}pfung mit dem Anmeldeanbieter, die nicht deine ist,\n\
                     - schalte eine Authenticator-App ab, die nicht deine ist,\n\
                     - erneuere die Wiederherstellungscodes,\n\
                     - widerrufe jeden API-Token, den du nicht kennst (\"API-Tokens verwalten\"\n\
                       auf der Kontoseite),\n\
                     - \u{e4}ndere dein Passwort und melde dich \u{fc}berall ab.\n\
                     Ein ge\u{e4}ndertes Passwort l\u{e4}sst die API-Tokens, wie sie sind; eines \u{fc}ber\n\
                     einen Link zum Zur\u{fc}cksetzen widerruft alle. Kannst du dich nicht anmelden\n\
                     oder bist du unsicher, frage den Betreiber dieser Instanz.\n\
                     \n\
                     {elsewhere}{last}-- \n\
                     stuffcloud auf {app}\n"
                )
            }
        };
        Rendered {
            subject: format!("stuffcloud: {subject}"),
            text,
        }
    }

    /// The mail in both languages, English first.
    #[must_use]
    pub fn render_bilingual(&self) -> Rendered {
        both(&self.render(Language::En), &self.render(Language::De))
    }
}

/// The last mail to the owner of an account that was deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeletedMail<'a> {
    /// When, as text in UTC.
    pub at: &'a str,
    /// The app address, so a person with several instances knows which one wrote.
    pub app: &'a str,
    /// The login name the account had.
    pub login: &'a str,
    /// Whether service accounts stay that somebody should look at.
    pub service_accounts: bool,
}

impl DeletedMail<'_> {
    /// What "everything stored about it" leaves out. No names: the mailbox may be read by somebody else.
    const fn stays(&self, language: Language) -> &'static str {
        match (self.service_accounts, language) {
            (false, _) => "",
            (true, Language::En) => {
                "Service accounts and their API tokens are not part of it and stay, also those made\n\
                 with this account. An admin of this instance should look at them.\n\n"
            }
            (true, Language::De) => {
                "Dienstkonten und ihre API-Tokens geh\u{f6}ren nicht dazu und bleiben, auch die, die mit\n\
                 diesem Konto erstellt wurden. Ein Admin dieser Instanz sollte sie sich ansehen.\n\n"
            }
        }
    }

    /// The subject and the text of the mail.
    #[must_use]
    pub fn render(&self, language: Language) -> Rendered {
        let Self { at, app, login, .. } = self;
        let stays = self.stays(language);
        match language {
            Language::En => Rendered {
                subject: "stuffcloud: your account was deleted".to_owned(),
                text: format!(
                    "Hello {login},\n\
                     \n\
                     the account \"{login}\" on\n\
                     {app}\n\
                     was deleted at {at}, with everything stored about it.\n\
                     Nobody can bring it back. This is the last mail about it.\n\
                     \n\
                     {stays}If you did not want this, ask the operator of this instance.\n\
                     \n\
                     -- \n\
                     stuffcloud on {app}\n"
                ),
            },
            Language::De => Rendered {
                subject: "stuffcloud: dein Konto wurde gel\u{f6}scht".to_owned(),
                text: format!(
                    "Hallo {login},\n\
                     \n\
                     das Konto \"{login}\" auf\n\
                     {app}\n\
                     wurde am {at} gel\u{f6}scht, mit allem, was dazu gespeichert war.\n\
                     Niemand kann es zur\u{fc}ckholen. Das ist die letzte Mail dazu.\n\
                     \n\
                     {stays}Wolltest du das nicht, frage den Betreiber dieser Instanz.\n\
                     \n\
                     -- \n\
                     stuffcloud auf {app}\n"
                ),
            },
        }
    }

    /// The mail in both languages, English first.
    #[must_use]
    pub fn render_bilingual(&self) -> Rendered {
        both(&self.render(Language::En), &self.render(Language::De))
    }
}

/// The mail to the owner of sites that go offline in some days, because the account may not host them any more.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostingMail<'a> {
    /// How many sites are online and go offline.
    pub sites: u64,
    /// When the first of them does, as text in UTC.
    pub until: &'a str,
    /// The app address, so a person with several instances knows which one wrote.
    pub app: &'a str,
    /// The login name of the account.
    pub login: &'a str,
}

impl HostingMail<'_> {
    /// The subject and the text of the mail.
    #[must_use]
    pub fn render(&self, language: Language) -> Rendered {
        let Self {
            sites,
            until,
            app,
            login,
        } = self;
        match language {
            Language::En => Rendered {
                subject: "stuffcloud: some of your sites will go offline".to_owned(),
                text: format!(
                    "Hello {login},\n\
                     \n\
                     the account \"{login}\" on\n\
                     {app}\n\
                     may no longer host some of its sites where they are: an admin or the sign-in\n\
                     provider changed its role, or who may host in a zone.\n\
                     \n\
                     Sites that are online now and go offline: {sites}\n\
                     They go offline at {until}, or some of them a little later.\n\
                     \n\
                     Nothing is deleted because of this, and the sites come back when the account may\n\
                     host there again. If you do not know why this happened, ask the operator of this\n\
                     instance.\n\
                     \n\
                     -- \n\
                     stuffcloud on {app}\n"
                ),
            },
            Language::De => Rendered {
                subject: "stuffcloud: einige deiner Seiten gehen offline".to_owned(),
                text: format!(
                    "Hallo {login},\n\
                     \n\
                     das Konto \"{login}\" auf\n\
                     {app}\n\
                     darf einige seiner Seiten dort, wo sie sind, nicht mehr hosten: Ein Admin oder der\n\
                     Anmeldeanbieter hat seine Rolle ge\u{e4}ndert, oder wer in einer Zone hosten darf.\n\
                     \n\
                     Seiten, die jetzt online sind und offline gehen: {sites}\n\
                     Sie gehen am {until} offline, einige vielleicht etwas sp\u{e4}ter.\n\
                     \n\
                     Deswegen wird nichts gel\u{f6}scht, und die Seiten kommen zur\u{fc}ck, wenn das Konto\n\
                     dort wieder hosten darf. Wei\u{df}t du nicht, warum das so ist, frage den Betreiber\n\
                     dieser Instanz.\n\
                     \n\
                     -- \n\
                     stuffcloud auf {app}\n"
                ),
            },
        }
    }

    /// The mail in both languages, English first.
    #[must_use]
    pub fn render_bilingual(&self) -> Rendered {
        both(&self.render(Language::En), &self.render(Language::De))
    }
}

/// The reminder to somebody whose time to set up a second factor is nearly over (#566, ADR 0080).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FactorMail<'a> {
    /// When the time is over, as text in UTC.
    pub until: &'a str,
    /// The app address, so a person with several instances knows which one wrote.
    pub app: &'a str,
    /// The login name of the account.
    pub login: &'a str,
}

impl FactorMail<'_> {
    /// The subject and the text of the mail.
    #[must_use]
    pub fn render(&self, language: Language) -> Rendered {
        let Self { until, app, login } = self;
        match language {
            Language::En => Rendered {
                subject: "stuffcloud: your account still needs a second factor".to_owned(),
                text: format!(
                    "Hello {login},\n\
                     \n\
                     the account \"{login}\" on\n\
                     {app}\n\
                     needs a second factor, and it has none yet: an authenticator app or a passkey.\n\
                     \n\
                     Set one up before {until}. Log in as always, and the page\n\
                     shows you how. After that time the account is locked until an admin releases it.\n\
                     \n\
                     Nothing is deleted because of this. If you have a question, ask the operator of\n\
                     this instance.\n\
                     \n\
                     -- \n\
                     stuffcloud on {app}\n"
                ),
            },
            Language::De => Rendered {
                subject: "stuffcloud: dein Konto braucht noch einen zweiten Faktor".to_owned(),
                text: format!(
                    "Hallo {login},\n\
                     \n\
                     das Konto \"{login}\" auf\n\
                     {app}\n\
                     braucht einen zweiten Faktor und hat noch keinen: eine Authenticator-App oder einen\n\
                     Passkey.\n\
                     \n\
                     Richte ihn vor {until} ein. Melde dich an wie immer, und die\n\
                     Seite zeigt dir, wie es geht. Danach ist das Konto gesperrt, bis ein Admin es\n\
                     freigibt.\n\
                     \n\
                     Deswegen wird nichts gel\u{f6}scht. Hast du eine Frage, wende dich an den Betreiber\n\
                     dieser Instanz.\n\
                     \n\
                     -- \n\
                     stuffcloud auf {app}\n"
                ),
            },
        }
    }

    /// The mail in both languages, English first.
    #[must_use]
    pub fn render_bilingual(&self) -> Rendered {
        both(&self.render(Language::En), &self.render(Language::De))
    }
}

/// The waits between delivery attempts, in seconds: 15 seconds, 1 minute, 5 minutes and 15
/// minutes after the first, second, third and fourth failed attempt. The fifth failure is final,
/// 21 minutes and 15 seconds after the first attempt, well inside the 60 minutes a reset link
/// lives.
pub const RETRY_DELAYS_SECS: [u64; 4] = [15, 60, 300, 900];

/// How many attempts a mail gets in all.
pub const MAX_ATTEMPTS: usize = RETRY_DELAYS_SECS.len() + 1;

/// The wait before the next attempt after `failed` attempts have failed (`failed` is at least
/// 1); `None` when the mail has had its last attempt.
#[must_use]
pub fn retry_delay(failed: usize) -> Option<Duration> {
    failed
        .checked_sub(1)
        .and_then(|index| RETRY_DELAYS_SECS.get(index))
        .map(|secs| Duration::from_secs(*secs))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::body::{BodyError, parse_action};

    fn mail(language: Language) -> ResetMail<'static> {
        ResetMail {
            language,
            app: "https://app.example.com",
            login: "alice",
            link: "https://app.example.com/password-reset#token=abc",
            valid_minutes: 60,
        }
    }

    #[test]
    fn the_english_mail() {
        let rendered = mail(Language::En).render();
        assert_eq!(rendered.subject, "stuffcloud: reset your password");
        assert_eq!(
            rendered.text,
            "Hello alice,\n\
             \n\
             someone asked to reset the password of the account \"alice\" on\n\
             https://app.example.com.\n\
             \n\
             To choose a new password, open this link within 60 minutes.\n\
             It works once:\n\
             \n\
             https://app.example.com/password-reset#token=abc\n\
             \n\
             If you did not ask for this, ignore this message: your password stays\n\
             as it is, and nobody can use the link without this message.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
    }

    #[test]
    fn the_german_mail() {
        let rendered = mail(Language::De).render();
        assert_eq!(rendered.subject, "stuffcloud: Passwort zur\u{fc}cksetzen");
        assert_eq!(
            rendered.text,
            "Hallo alice,\n\
             \n\
             jemand hat darum gebeten, das Passwort des Kontos \"alice\" auf\n\
             https://app.example.com zur\u{fc}ckzusetzen.\n\
             \n\
             Um ein neues Passwort zu w\u{e4}hlen, \u{f6}ffne diesen Link innerhalb von\n\
             60 Minuten. Er funktioniert nur einmal:\n\
             \n\
             https://app.example.com/password-reset#token=abc\n\
             \n\
             Wenn du das nicht angefordert hast, ignoriere diese Nachricht: Dein\n\
             Passwort bleibt, wie es ist, und ohne diese Nachricht kann niemand den\n\
             Link benutzen.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
    }

    #[test]
    fn the_mail_about_sites_that_go_offline() {
        let mail = HostingMail {
            sites: 3,
            until: "2027-01-08T12:00:00Z",
            app: "https://app.example.com",
            login: "alice",
        };
        let english = mail.render(Language::En);
        assert_eq!(
            english.subject,
            "stuffcloud: some of your sites will go offline"
        );
        assert_eq!(
            english.text,
            "Hello alice,\n\
             \n\
             the account \"alice\" on\n\
             https://app.example.com\n\
             may no longer host some of its sites where they are: an admin or the sign-in\n\
             provider changed its role, or who may host in a zone.\n\
             \n\
             Sites that are online now and go offline: 3\n\
             They go offline at 2027-01-08T12:00:00Z, or some of them a little later.\n\
             \n\
             Nothing is deleted because of this, and the sites come back when the account may\n\
             host there again. If you do not know why this happened, ask the operator of this\n\
             instance.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
        let german = mail.render(Language::De);
        assert_eq!(
            german.subject,
            "stuffcloud: einige deiner Seiten gehen offline"
        );
        assert_eq!(
            german.text,
            "Hallo alice,\n\
             \n\
             das Konto \"alice\" auf\n\
             https://app.example.com\n\
             darf einige seiner Seiten dort, wo sie sind, nicht mehr hosten: Ein Admin oder der\n\
             Anmeldeanbieter hat seine Rolle ge\u{e4}ndert, oder wer in einer Zone hosten darf.\n\
             \n\
             Seiten, die jetzt online sind und offline gehen: 3\n\
             Sie gehen am 2027-01-08T12:00:00Z offline, einige vielleicht etwas sp\u{e4}ter.\n\
             \n\
             Deswegen wird nichts gel\u{f6}scht, und die Seiten kommen zur\u{fc}ck, wenn das Konto\n\
             dort wieder hosten darf. Wei\u{df}t du nicht, warum das so ist, frage den Betreiber\n\
             dieser Instanz.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
        let both = mail.render_bilingual();
        assert_eq!(
            both.subject,
            format!("{} / {}", english.subject, german.subject)
        );
        assert_eq!(
            both.text,
            format!("{}\n==========\n\n{}", english.text, german.text)
        );
    }

    #[test]
    fn the_reminder_of_a_second_factor() {
        let mail = FactorMail {
            until: "2027-01-08T12:00:00Z",
            app: "https://app.example.com",
            login: "alice",
        };
        let english = mail.render(Language::En);
        assert_eq!(
            english.subject,
            "stuffcloud: your account still needs a second factor"
        );
        assert_eq!(
            english.text,
            "Hello alice,\n\
             \n\
             the account \"alice\" on\n\
             https://app.example.com\n\
             needs a second factor, and it has none yet: an authenticator app or a passkey.\n\
             \n\
             Set one up before 2027-01-08T12:00:00Z. Log in as always, and the page\n\
             shows you how. After that time the account is locked until an admin releases it.\n\
             \n\
             Nothing is deleted because of this. If you have a question, ask the operator of\n\
             this instance.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
        let german = mail.render(Language::De);
        assert_eq!(
            german.subject,
            "stuffcloud: dein Konto braucht noch einen zweiten Faktor"
        );
        assert_eq!(
            german.text,
            "Hallo alice,\n\
             \n\
             das Konto \"alice\" auf\n\
             https://app.example.com\n\
             braucht einen zweiten Faktor und hat noch keinen: eine Authenticator-App oder einen\n\
             Passkey.\n\
             \n\
             Richte ihn vor 2027-01-08T12:00:00Z ein. Melde dich an wie immer, und die\n\
             Seite zeigt dir, wie es geht. Danach ist das Konto gesperrt, bis ein Admin es\n\
             freigibt.\n\
             \n\
             Deswegen wird nichts gel\u{f6}scht. Hast du eine Frage, wende dich an den Betreiber\n\
             dieser Instanz.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
        let both = mail.render_bilingual();
        assert_eq!(
            both.subject,
            format!("{} / {}", english.subject, german.subject)
        );
        assert_eq!(
            both.text,
            format!("{}\n==========\n\n{}", english.text, german.text)
        );
    }

    #[test]
    fn the_mails_are_plain_text_without_a_second_link() {
        for language in [Language::En, Language::De] {
            let rendered = mail(language).render();
            assert!(!rendered.subject.contains(['\r', '\n']));
            assert!(!rendered.text.contains(['\r', '<', '>']));
            // The link is the only line with a path; the app address is named, not linked
            // twice as a URL with a query or a fragment.
            let links = rendered
                .text
                .lines()
                .filter(|line| line.contains("#token="))
                .count();
            assert_eq!(links, 1);
            assert!(!rendered.text.contains("src="));
            assert!(!rendered.text.contains("http://"));
        }
    }

    #[test]
    fn the_minutes_come_from_the_caller() {
        let mut reset = mail(Language::En);
        reset.valid_minutes = 15;
        assert!(reset.render().text.contains("within 15 minutes"));
        reset.language = Language::De;
        assert!(reset.render().text.contains("von\n15 Minuten"));
    }

    const fn change(change: SignInChange, last: bool) -> ChangeMail<'static> {
        ChangeMail {
            change,
            at: "2026-12-23T14:05:00Z",
            last,
            app: "https://app.example.com",
            login: "alice",
        }
    }

    #[test]
    fn the_english_notice_of_a_change() {
        let rendered = change(SignInChange::PasskeyAdded, false).render(Language::En);
        assert_eq!(rendered.subject, "stuffcloud: a passkey was added");
        assert_eq!(
            rendered.text,
            "Hello alice,\n\
             \n\
             a way to sign in to the account \"alice\" on\n\
             https://app.example.com\n\
             changed on 2026-12-23T14:05:00Z:\n\
             \n\
             A passkey was added. Whoever holds it can sign in without the password.\n\
             \n\
             If that was you, there is nothing to do.\n\
             \n\
             If it was not, somebody else can use your account. Sign in and\n\
             - remove every passkey you do not know,\n\
             - unlink an account of the sign-in provider that is not yours,\n\
             - turn off an authenticator app that is not yours,\n\
             - renew the recovery codes,\n\
             - revoke every API token you do not know (\"Manage API tokens\" on the\n\
               account page),\n\
             - change your password and sign out everywhere.\n\
             A changed password leaves the API tokens as they are; one set with a reset\n\
             link revokes them all. If you cannot sign in, or are not sure, ask the\n\
             operator of this instance.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
    }

    #[test]
    fn the_german_notice_of_a_change_that_is_the_last_for_now() {
        let rendered = change(SignInChange::TotpOff, true).render(Language::De);
        assert_eq!(
            rendered.subject,
            "stuffcloud: die Authenticator-App wurde abgeschaltet"
        );
        assert_eq!(
            rendered.text,
            "Hallo alice,\n\
             \n\
             beim Konto \"alice\" auf\n\
             https://app.example.com\n\
             hat sich am 2026-12-23T14:05:00Z ein Weg zur Anmeldung ge\u{e4}ndert:\n\
             \n\
             Die Authenticator-App wurde als zweiter Faktor abgeschaltet.\n\
             \n\
             Warst du das, ist nichts zu tun.\n\
             \n\
             Warst du es nicht, kann jemand anderes dein Konto benutzen. Melde dich an,\n\
             - entferne jeden Passkey, den du nicht kennst,\n\
             - entferne eine Verkn\u{fc}pfung mit dem Anmeldeanbieter, die nicht deine ist,\n\
             - schalte eine Authenticator-App ab, die nicht deine ist,\n\
             - erneuere die Wiederherstellungscodes,\n\
             - widerrufe jeden API-Token, den du nicht kennst (\"API-Tokens verwalten\"\n\
               auf der Kontoseite),\n\
             - \u{e4}ndere dein Passwort und melde dich \u{fc}berall ab.\n\
             Ein ge\u{e4}ndertes Passwort l\u{e4}sst die API-Tokens, wie sie sind; eines \u{fc}ber\n\
             einen Link zum Zur\u{fc}cksetzen widerruft alle. Kannst du dich nicht anmelden\n\
             oder bist du unsicher, frage den Betreiber dieser Instanz.\n\
             \n\
             Das ist f\u{fc}r eine Stunde die letzte Mail \u{fc}ber eine \u{c4}nderung dieser Art. Weitere\n\
             stehen auf deiner Kontoseite.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
    }

    #[test]
    fn a_notice_says_when_it_is_the_last_for_now() {
        for (language, words) in [
            (
                Language::En,
                "This is the last mail about a change of this kind",
            ),
            (Language::De, "f\u{fc}r eine Stunde die letzte Mail"),
        ] {
            for last in [false, true] {
                let text = change(SignInChange::PasskeyAdded, last)
                    .render(language)
                    .text;
                assert_eq!(text.contains(words), last, "{words}");
            }
        }
    }

    /// #430: a reset link revokes the tokens of the account, and this one is none of them.
    #[test]
    fn the_advice_about_a_token_of_a_service_account_leads_to_the_admin_area() {
        for kind in SignInChange::ALL {
            let service = matches!(
                kind,
                SignInChange::ServiceTokenCreated | SignInChange::ServiceTokenChanged
            );
            for last in [false, true] {
                let mail = change(kind, last);
                let english = mail.render(Language::En).text;
                let german = mail.render(Language::De).text;
                assert_eq!(
                    english.contains(
                        "\n\n\
                         This token belongs to the service account: nothing you do with your own account\n\
                         revokes it. Look at the tokens of the service accounts in the admin area and revoke\n\
                         those you do not know, or ask another admin.\n\
                         \n"
                    ),
                    service,
                    "{english}"
                );
                assert_eq!(
                    german.contains(
                        "\n\n\
                         Die API-Tokens eines Dienstkontos sind keine deines Kontos: Nichts, was du dort\n\
                         tust, widerruft sie. Sieh sie dir im Admin-Bereich an und widerrufe, was du nicht\n\
                         kennst, oder frage einen anderen Admin.\n\
                         \n"
                    ),
                    service,
                    "{german}"
                );
            }
        }
    }

    #[test]
    fn every_change_has_words_of_its_own_in_both_languages() {
        let mut subjects = std::collections::BTreeSet::new();
        for kind in SignInChange::ALL {
            let mail = change(kind, false);
            let (english, german) = (mail.render(Language::En), mail.render(Language::De));
            let both = mail.render_bilingual();
            assert_eq!(
                both.subject,
                format!("{} / {}", english.subject, german.subject)
            );
            assert_eq!(
                both.text,
                format!("{}\n==========\n\n{}", english.text, german.text)
            );
            for language in [Language::En, Language::De] {
                let (subject, sentence) = mail.words(language);
                assert!(sentence.ends_with('.'), "{sentence}");
                assert!(mail.render(language).text.contains(sentence), "{sentence}");
                assert!(subjects.insert(subject), "{subject} twice");
            }
        }
    }

    #[test]
    fn the_mail_about_a_deleted_account() {
        let mail = DeletedMail {
            at: "2026-12-24T10:00:00Z",
            app: "https://app.example.com",
            login: "alice",
            service_accounts: false,
        };
        let english = mail.render(Language::En);
        assert_eq!(english.subject, "stuffcloud: your account was deleted");
        assert_eq!(
            english.text,
            "Hello alice,\n\
             \n\
             the account \"alice\" on\n\
             https://app.example.com\n\
             was deleted at 2026-12-24T10:00:00Z, with everything stored about it.\n\
             Nobody can bring it back. This is the last mail about it.\n\
             \n\
             If you did not want this, ask the operator of this instance.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
        let german = mail.render(Language::De);
        assert_eq!(german.subject, "stuffcloud: dein Konto wurde gel\u{f6}scht");
        assert_eq!(
            german.text,
            "Hallo alice,\n\
             \n\
             das Konto \"alice\" auf\n\
             https://app.example.com\n\
             wurde am 2026-12-24T10:00:00Z gel\u{f6}scht, mit allem, was dazu gespeichert war.\n\
             Niemand kann es zur\u{fc}ckholen. Das ist die letzte Mail dazu.\n\
             \n\
             Wolltest du das nicht, frage den Betreiber dieser Instanz.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
        assert_eq!(
            mail.render_bilingual(),
            Rendered {
                subject: format!("{} / {}", english.subject, german.subject),
                text: format!("{}\n==========\n\n{}", english.text, german.text),
            }
        );
    }

    /// #445: "with everything stored about it" was all the mail said, although a token somebody else had made for a
    /// service account stays.
    #[test]
    fn the_mail_about_a_deleted_account_names_what_stays() {
        let mail = |service_accounts| DeletedMail {
            at: "2026-12-24T10:00:00Z",
            app: "https://app.example.com",
            login: "alice",
            service_accounts,
        };
        for (language, stays, next) in [
            (
                Language::En,
                "Service accounts and their API tokens are not part of it and stay, also those made\n\
                 with this account. An admin of this instance should look at them.\n\n",
                "If you did not want this",
            ),
            (
                Language::De,
                "Dienstkonten und ihre API-Tokens geh\u{f6}ren nicht dazu und bleiben, auch die, die mit\n\
                 diesem Konto erstellt wurden. Ein Admin dieser Instanz sollte sie sich ansehen.\n\n",
                "Wolltest du das nicht",
            ),
        ] {
            let (without, with) = (mail(false).render(language), mail(true).render(language));
            assert_eq!(with.subject, without.subject);
            assert_eq!(
                with.text,
                without.text.replace(next, &format!("{stays}{next}"))
            );
            assert_ne!(with.text, without.text);
        }
    }

    #[test]
    fn languages() {
        assert_eq!(Language::default(), Language::En);
        assert_eq!(Language::En.as_str(), "en");
        assert_eq!(Language::De.as_str(), "de");
        for language in [Language::En, Language::De] {
            assert_eq!(
                serde_json::to_value(language).unwrap(),
                json!(language.as_str())
            );
            let back: Language = serde_json::from_value(json!(language.as_str())).unwrap();
            assert_eq!(back, language);
        }
        for bad in ["EN", "fr", "", "en-US", "de "] {
            assert!(
                serde_json::from_value::<Language>(json!(bad)).is_err(),
                "{bad}"
            );
        }
    }

    #[test]
    fn the_request_document() {
        let parsed: ResetMailRequest = parse_action(br#"{"login":"alice"}"#).unwrap();
        assert_eq!(parsed.login, "alice");
        assert_eq!(parsed.language, None);
        assert_eq!(parsed.language(), Language::En);
        let parsed: ResetMailRequest =
            parse_action(br#"{"login":"alice@example.com","language":"de"}"#).unwrap();
        assert_eq!(parsed.language(), Language::De);
        let parsed: ResetMailRequest =
            parse_action(br#"{"login":"alice","language":null}"#).unwrap();
        assert_eq!(parsed.language(), Language::En);
    }

    #[test]
    fn the_request_document_is_checked() {
        let errors = |body: &str| match parse_action::<ResetMailRequest>(body.as_bytes()) {
            Err(BodyError::Invalid(errors)) => errors
                .into_iter()
                .map(|e| (e.pointer.as_str().to_owned(), e.code, e.detail))
                .collect::<Vec<_>>(),
            other => panic!("{other:?}"),
        };
        assert_eq!(
            errors("{}"),
            vec![(
                "/login".to_owned(),
                FieldErrorCode::MissingField,
                "missing field \"login\"".to_owned()
            )]
        );
        assert_eq!(
            errors(r#"{"login":""}"#),
            vec![(
                "/login".to_owned(),
                FieldErrorCode::InvalidValue,
                "login must have 1 to 320 bytes, not 0".to_owned()
            )]
        );
        let long = format!(r#"{{"login":"{}"}}"#, "a".repeat(MAX_IDENTIFIER_LEN + 1));
        assert_eq!(
            errors(&long),
            vec![(
                "/login".to_owned(),
                FieldErrorCode::InvalidValue,
                "login must have 1 to 320 bytes, not 321".to_owned()
            )]
        );
        let fits = format!(r#"{{"login":"{}"}}"#, "a".repeat(MAX_IDENTIFIER_LEN));
        assert!(parse_action::<ResetMailRequest>(fits.as_bytes()).is_ok());
        assert_eq!(
            errors(r#"{"login":"a","language":"fr"}"#)[0].0,
            "/language".to_owned()
        );
        assert_eq!(
            errors(r#"{"login":"a","extra":1}"#),
            vec![(
                "/extra".to_owned(),
                FieldErrorCode::UnknownField,
                "unknown field \"extra\"".to_owned()
            )]
        );
    }

    fn failure(alert: FailureAlert) -> FailureMail<'static> {
        FailureMail {
            alert,
            app: "https://app.example.com",
            login: "alice",
        }
    }

    #[test]
    fn the_paused_notice_in_english() {
        let rendered = failure(FailureAlert::Paused).render(Language::En);
        assert_eq!(
            rendered.subject,
            "stuffcloud: wrong codes for your second factor"
        );
        assert_eq!(
            rendered.text,
            "Hello alice,\n\
             \n\
             someone signed in to the account \"alice\" on\n\
             https://app.example.com\n\
             with the right password and then gave 6 wrong codes for the second factor.\n\
             \n\
             Further codes of the authenticator app are paused for a while after every wrong one. A recovery code still works.\n\
             \n\
             If that was you (for example an app with a wrong clock), wait or use a recovery code. If it was not, somebody knows your password: change it now.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
    }

    #[test]
    fn the_locked_notice_in_english() {
        let rendered = failure(FailureAlert::Locked).render(Language::En);
        assert_eq!(rendered.subject, "stuffcloud: your second factor is locked");
        assert_eq!(
            rendered.text,
            "Hello alice,\n\
             \n\
             someone signed in to the account \"alice\" on\n\
             https://app.example.com\n\
             with the right password and then gave 20 wrong codes in a row for the second factor.\n\
             \n\
             The authenticator app is locked for signing in until a recovery code is used. The operator of this instance can reset the second factor too.\n\
             \n\
             If that was you, sign in with a recovery code. If it was not, somebody knows your password: change it now.\n\
             \n\
             -- \n\
             stuffcloud on https://app.example.com\n"
        );
    }

    #[test]
    fn the_paused_notice_in_german() {
        let rendered = failure(FailureAlert::Paused).render(Language::De);
        assert_eq!(
            rendered.subject,
            "stuffcloud: falsche Codes f\u{fc}r deinen zweiten Faktor"
        );
        assert_eq!(
            rendered.text,
            "Hallo alice,\n\
             \n\
             jemand hat sich mit dem richtigen Passwort beim Konto \"alice\" auf\n\
             https://app.example.com\n\
             angemeldet und dann 6 falsche Codes f\u{fc}r den zweiten Faktor eingegeben.\n\
             \n\
             Weitere Codes der Authenticator-App werden nach jedem falschen eine Weile nicht gepr\u{fc}ft. Ein Wiederherstellungscode funktioniert weiter.\n\
             \n\
             Warst du das (zum Beispiel mit einer falsch gehenden Uhr in der App), warte oder nimm einen Wiederherstellungscode. Warst du es nicht, kennt jemand dein Passwort: \u{e4}ndere es jetzt.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
    }

    #[test]
    fn the_locked_notice_in_german() {
        let rendered = failure(FailureAlert::Locked).render(Language::De);
        assert_eq!(
            rendered.subject,
            "stuffcloud: dein zweiter Faktor ist gesperrt"
        );
        assert_eq!(
            rendered.text,
            "Hallo alice,\n\
             \n\
             jemand hat sich mit dem richtigen Passwort beim Konto \"alice\" auf\n\
             https://app.example.com\n\
             angemeldet und dann 20 falsche Codes hintereinander f\u{fc}r den zweiten Faktor eingegeben.\n\
             \n\
             Die Authenticator-App ist f\u{fc}r die Anmeldung gesperrt, bis ein Wiederherstellungscode benutzt wird. Der Betreiber dieser Instanz kann den zweiten Faktor auch zur\u{fc}cksetzen.\n\
             \n\
             Warst du das, melde dich mit einem Wiederherstellungscode an. Warst du es nicht, kennt jemand dein Passwort: \u{e4}ndere es jetzt.\n\
             \n\
             -- \n\
             stuffcloud auf https://app.example.com\n"
        );
    }

    #[test]
    fn the_notice_says_how_many_codes_the_alert_is_about() {
        // The numbers in the text are the thresholds of the rule, not literals of the text.
        assert!(
            failure(FailureAlert::Paused)
                .render(Language::En)
                .text
                .contains(&format!("gave {} wrong codes", FREE_FAILURES + 1))
        );
        assert!(
            failure(FailureAlert::Locked)
                .render(Language::En)
                .text
                .contains(&format!("gave {LOCK_AFTER_FAILURES} wrong codes in a row"))
        );
    }

    #[test]
    fn the_bilingual_notice_holds_both_texts() {
        for alert in [FailureAlert::Paused, FailureAlert::Locked] {
            let mail = failure(alert);
            let english = mail.render(Language::En);
            let german = mail.render(Language::De);
            let both = mail.render_bilingual();
            assert_eq!(
                both.subject,
                format!("{} / {}", english.subject, german.subject)
            );
            assert_eq!(
                both.text,
                format!("{}\n==========\n\n{}", english.text, german.text)
            );
            assert!(!both.subject.contains(['\r', '\n']));
        }
    }

    #[test]
    fn the_notices_are_plain_text_without_a_link_or_a_code() {
        for alert in [FailureAlert::Paused, FailureAlert::Locked] {
            let mail = failure(alert);
            for rendered in [
                mail.render(Language::En),
                mail.render(Language::De),
                mail.render_bilingual(),
            ] {
                assert!(!rendered.subject.contains(['\r', '\n']));
                assert!(!rendered.text.contains(['\r', '<', '>']));
                // The app address is named once per language, never a path, query or fragment
                // that could carry a token.
                assert!(!rendered.text.contains("http://"));
                assert!(!rendered.text.contains("token"));
                assert!(!rendered.text.contains('#'));
                assert!(!rendered.text.contains('?'));
                for line in rendered.text.lines() {
                    assert!(line.len() <= 200, "{line}");
                }
                // Nothing that looks like a code of either kind.
                assert!(
                    !rendered
                        .text
                        .as_bytes()
                        .windows(6)
                        .any(|w| w.iter().all(u8::is_ascii_digit)),
                    "{}",
                    rendered.text
                );
            }
        }
    }

    #[test]
    fn the_retry_schedule() {
        assert_eq!(retry_delay(0), None);
        assert_eq!(retry_delay(1), Some(Duration::from_secs(15)));
        assert_eq!(retry_delay(2), Some(Duration::from_mins(1)));
        assert_eq!(retry_delay(3), Some(Duration::from_mins(5)));
        assert_eq!(retry_delay(4), Some(Duration::from_mins(15)));
        assert_eq!(retry_delay(5), None);
        assert_eq!(retry_delay(usize::MAX), None);
        assert_eq!(MAX_ATTEMPTS, 5);
        // The last attempt starts before the reset link (60 minutes) has expired, with room
        // for the attempt itself.
        let total: u64 = RETRY_DELAYS_SECS.iter().sum();
        assert_eq!(total, 1275);
        assert!(total < 40 * 60);
    }
}
