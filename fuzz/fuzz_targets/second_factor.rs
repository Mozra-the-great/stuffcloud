//! Feeds arbitrary text to the parsers of the second factor and the provisioning URI. Fails on a
//! panic and when a verdict breaks a rule of `stuffcloud_core::{base32, totp, recovery,
//! second_factor}`: base32 is canonical (a decoded text encodes back to itself, and an encoded
//! byte string decodes back); a secret has exactly 32 canonical symbols and survives its text
//! form; a code is six digits (spaces ignored) below one million and survives its display; a
//! recovery code is sixteen base32 symbols in any case with spaces and hyphens ignored and
//! survives its text form; what a person types is a code or a recovery code, never both; no
//! printed form of a secret or a code contains the secret (`Debug` is redacted); and the
//! provisioning URI of any issuer and account is one URI with a single query, five parameters, no
//! whitespace and the account and issuer percent-encoded, whatever they contain.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::base32;
use stuffcloud_core::recovery::{CODE_BYTES, CODE_SYMBOLS, RecoveryCode};
use stuffcloud_core::second_factor::{
    MAX_CODE_BYTES, SecondFactor, SecondFactorLoginRequest, StepUpRequest, TotpConfirmRequest,
};
use stuffcloud_core::totp::{
    Code, DIGITS, SECRET_BYTES, SECRET_TEXT_LEN, Secret, provisioning_uri,
};

fn check_text(text: &str) {
    if let Some(bytes) = base32::decode(text) {
        assert_eq!(base32::encode(&bytes), text);
    }
    if let Ok(secret) = Secret::parse(text) {
        assert_eq!(text.len(), SECRET_TEXT_LEN);
        assert_eq!(secret.to_base32(), text);
        assert_eq!(
            base32::decode(text).map(|bytes| bytes.len()),
            Some(SECRET_BYTES)
        );
        assert_eq!(format!("{secret:?}"), "Secret(<redacted>)");
    }
    let code = Code::parse(text);
    if let Ok(code) = code {
        let digits: String = text.chars().filter(|character| *character != ' ').collect();
        assert_eq!(digits.len(), DIGITS);
        assert!(digits.bytes().all(|byte| byte.is_ascii_digit()));
        assert!(code.value() < 1_000_000);
        assert_eq!(code.to_string(), digits);
        assert_eq!(Code::parse(&code.to_string()), Ok(code));
        assert!(!format!("{code:?}").contains(&digits));
    }
    let recovery = RecoveryCode::parse(text);
    if let Ok(recovery) = &recovery {
        let shown = recovery.to_text();
        assert_eq!(shown.len(), CODE_SYMBOLS + 3);
        assert_eq!(RecoveryCode::parse(&shown).as_ref(), Ok(recovery));
        assert_eq!(recovery.as_bytes().len(), CODE_BYTES);
        let symbols: String = text
            .chars()
            .filter(|character| !matches!(character, ' ' | '-'))
            .map(|character| character.to_ascii_uppercase())
            .collect();
        assert_eq!(symbols.len(), CODE_SYMBOLS);
        assert_eq!(base32::decode(&symbols), Some(recovery.as_bytes().to_vec()));
        assert_eq!(format!("{recovery:?}"), "RecoveryCode(<redacted>)");
    }
    match SecondFactor::parse(text) {
        Ok(SecondFactor::Totp(parsed)) => {
            assert_eq!(code, Ok(parsed));
            assert!(recovery.is_err());
        }
        Ok(SecondFactor::Recovery(parsed)) => {
            assert!(code.is_err());
            assert_eq!(recovery, Ok(parsed));
        }
        Err(_) => {
            assert!(code.is_err());
            assert!(recovery.is_err());
        }
    }
}

fn check_uri(issuer: &str, account: &str) {
    let secret = Secret::from_bytes([0x5a; SECRET_BYTES]);
    let uri = provisioning_uri(issuer, account, &secret);
    assert!(uri.starts_with("otpauth://totp/"));
    assert!(uri.is_ascii());
    assert!(
        !uri.bytes()
            .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
    );
    assert_eq!(uri.matches('?').count(), 1);
    assert_eq!(uri.matches('#').count(), 0);
    let (path, query) = uri.split_once('?').unwrap();
    // The label is `issuer:account`, each percent-encoded, so the only ':' is the separator.
    assert_eq!(path.matches(':').count(), 2);
    assert_eq!(path.matches('/').count(), 3);
    let parameters: Vec<&str> = query.split('&').collect();
    assert_eq!(parameters.len(), 5);
    assert_eq!(parameters[0], format!("secret={}", secret.to_base32()));
    assert_eq!(parameters[2], "algorithm=SHA1");
    assert_eq!(parameters[3], "digits=6");
    assert_eq!(parameters[4], "period=30");
    assert!(parameters[1].starts_with("issuer="));
    assert!(!parameters[1][7..].contains('='));
}

fuzz_target!(|data: &[u8]| {
    let Ok(text) = std::str::from_utf8(data) else {
        return;
    };
    check_text(text);
    // The request documents take the same text and accept it exactly when the parsers do.
    let confirm = TotpConfirmRequest {
        code: text.to_owned(),
    };
    assert_eq!(
        stuffcloud_core::body::Action::validate(&confirm).is_empty(),
        Code::parse(text).is_ok()
    );
    let step_up = StepUpRequest {
        password: "x".to_owned(),
        code: Some(text.to_owned()),
    };
    let login = SecondFactorLoginRequest {
        challenge: "0".repeat(64),
        code: text.to_owned(),
    };
    let accepted = text.len() <= MAX_CODE_BYTES && SecondFactor::parse(text).is_ok();
    assert_eq!(
        stuffcloud_core::body::Action::validate(&step_up).is_empty(),
        accepted
    );
    assert_eq!(
        stuffcloud_core::body::Action::validate(&login).is_empty(),
        accepted
    );
    // The first line is the issuer and the rest the account (a split of the input).
    let (issuer, account) = text.split_once('\n').unwrap_or((text, text));
    check_uri(issuer, account);
});
