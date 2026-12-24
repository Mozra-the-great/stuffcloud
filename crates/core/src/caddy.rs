//! The part of the Caddy configuration that is a rule of stuffcloud, as text (ADR 0049).
//!
//! `docker/caddy/serving.caddy` is this text (`stuffcloud-app caddyfile`; a test here fails when the
//! file is stale). It holds snippets: a Caddyfile brings the addresses and the listeners and
//! imports them. Nothing in it depends on the state of an instance.

use std::fmt::Write as _;

use crate::headers::{HeaderSet, STRICT_TRANSPORT_SECURITY};

/// The whole file.
#[must_use]
pub fn serving() -> String {
    let mut text = String::from(HEAD);
    text.push_str(&app());
    text
}

const HEAD: &str = "\
# Generated from crates/core/src/caddy.rs, do not edit:
#   cargo run -q -p stuffcloud-app -- caddyfile > docker/caddy/serving.caddy
# The header sets are those of docs/security/hosting.md, section 6. ADR 0049 says how it fits together.
";

/// A `header` block that sets every header of `set`.
fn header_block(set: HeaderSet, indent: &str) -> String {
    let mut text = format!("{indent}header {{\n");
    for (name, value) in set.headers() {
        // Writing to a `String` cannot fail.
        let _ = writeln!(text, "{indent}\t{name} \"{value}\"");
    }
    let _ = writeln!(text, "{indent}}}");
    text
}

/// The snippet of the app address.
fn app() -> String {
    let set = header_block(HeaderSet::App, "\t\t");
    let (hsts, max_age) = STRICT_TRANSPORT_SECURITY;
    format!(
        "
# The app address: `import stuffcloud_app <directory of the web build> <address of app>`. LAN listener only.
(stuffcloud_app) {{
	header {{
		-Server
		-Via
		defer
	}}

	# The API sets its own, stricter headers (crates/app/src/middleware.rs).
	handle /api/* {{
		header {hsts} \"{max_age}\"
		reverse_proxy {{args[1]}}
	}}

	handle {{
{set}		root * {{args[0]}}
		encode zstd gzip

		# Hashed build output: cached for good, and never the index page (a missing asset is a 404).
		@assets path /assets/*
		handle @assets {{
			header Cache-Control \"public, max-age=31536000, immutable\"
			file_server
		}}

		# The offline service worker (ADR 0017): its fixed name at the root makes the whole app its scope.
		# Asked for again each time, and never the index page: a missing worker is a 404, which the app ignores.
		@worker path /sw.js
		handle @worker {{
			header Cache-Control no-cache
			file_server
		}}

		# Everything else is a route of the single-page app (ADR 0011).
		handle {{
			header Cache-Control no-cache
			try_files {{path}} /index.html
			file_server
		}}
	}}

	# Caddy's own answers (a missing asset, `app` not running). Never kept: the address of an asset is right
	# again after the next deployment.
	handle_errors {{
{set}		header {{
			Cache-Control no-store
			-Server
		}}
		respond \"\" {{err.status_code}}
	}}
}}
"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_committed_file_is_this_text() {
        assert_eq!(
            include_str!("../../../docker/caddy/serving.caddy"),
            serving(),
            "run: cargo run -q -p stuffcloud-app -- caddyfile > docker/caddy/serving.caddy"
        );
    }

    #[test]
    fn every_header_of_the_app_is_on_its_files_and_on_its_errors() {
        let text = serving();
        for (name, value) in HeaderSet::App.headers() {
            let line = format!("\t\t\t{name} \"{value}\"\n");
            assert_eq!(text.matches(&line).count(), 2, "{name}");
        }
    }
}
