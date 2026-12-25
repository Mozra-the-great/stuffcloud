//! Feeds a cookie value to `stuffcloud_core::site_pass`, and the same bytes as the end of a pass, a host and a time. Fails
//! on a panic, when a value that we did not sign counts, and when a pass that we did sign counts for another site, another
//! password, another key or longer than its time.
#![no_main]

use libfuzzer_sys::fuzz_target;
use stuffcloud_core::site_pass::{PASS_SECONDS, PassKey, PasswordVersion, is_valid, issue};

fuzz_target!(|data: &[u8]| {
    let key = PassKey::new([7; 32]);
    let other_key = PassKey::new([8; 32]);
    let version = PasswordVersion([9; 16]);
    let mut time = [0_u8; 8];
    for (slot, byte) in time.iter_mut().zip(data) {
        *slot = *byte;
    }
    let now = i64::from_be_bytes(time);
    let host = String::from_utf8_lossy(data);
    let keys = [other_key.clone(), key.clone()];
    // Whoever has no key would have to guess 192 bits.
    assert!(!is_valid(&keys, data, "site.example.org", &version, now));
    let pass = issue(&key, &host, &version, now).to_hex();
    let end = now.saturating_add(PASS_SECONDS.into());
    let counts = |host: &str, version, now| is_valid(&keys, pass.as_bytes(), host, version, now);
    // At the end of all time there is no later end, so nothing is left.
    if end > now {
        assert!(counts(&host, &version, now));
        assert!(counts(&host, &version, end - 1));
    }
    assert!(!counts(&host, &version, end));
    assert!(!counts(&format!("{host}x"), &version, now));
    assert!(!counts(&host, &PasswordVersion([10; 16]), now));
    assert!(!is_valid(
        &[other_key],
        pass.as_bytes(),
        &host,
        &version,
        now
    ));
});
