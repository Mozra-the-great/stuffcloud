//! The part of the Caddy configuration that is a rule of stuffcloud, as text (ADR 0049).
//!
//! `docker/caddy/serving.caddy` is this text (`stuffcloud-app caddyfile`; a test here fails when the
//! file is stale). It holds snippets: a Caddyfile brings the addresses and the listeners and
//! imports them. Nothing in it depends on the state of an instance.

use std::fmt::Write as _;

use crate::content_type::{CONTENT_RULES, Delivery, OTHER, PLAIN_TEXT};
use crate::headers::{FRAME_ANCESTORS, HeaderSet, NO_STORE, REVALIDATE, STRICT_TRANSPORT_SECURITY};
use crate::hosting::{SiteClass, Visibility};
use crate::site_route::{NO_INTERSTITIAL, SiteKind};

/// The whole file.
#[must_use]
pub fn serving() -> String {
    let mut text = String::from(HEAD);
    text.push_str(&app());
    text.push_str(&platform_pages());
    for class in [SiteClass::Anonymous, SiteClass::Account] {
        text.push_str(&files(class));
    }
    text.push_str(EDGE);
    text.push_str(&tunnel_tls());
    text.push_str(&site_parts());
    for listener in [Listener::Lan, Listener::Tunnel] {
        text.push_str(&sites(listener));
    }
    text
}

/// Where a request came in. Nothing else says whether it is from the internet (ADR 0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Listener {
    Lan,
    Tunnel,
}

impl Listener {
    const fn name(self) -> &'static str {
        match self {
            Self::Lan => "lan",
            Self::Tunnel => "tunnel",
        }
    }

    /// Whether sites of this kind are served here.
    fn serves(self, kind: SiteKind) -> bool {
        match self {
            Self::Lan => true,
            Self::Tunnel => kind.visibility() == Visibility::Public,
        }
    }
}

const fn class_name(class: SiteClass) -> &'static str {
    match class {
        SiteClass::Anonymous => "anonymous",
        SiteClass::Account => "account",
    }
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

/// What a visitor reads on a page of ours. English and German on the same page: it has no script and nobody asks who
/// reads it.
struct Page {
    snippet: &'static str,
    status: &'static str,
    english: (&'static str, &'static str),
    german: (&'static str, &'static str),
    /// Links below each text, English and German.
    links: &'static [(&'static str, &'static str, &'static str)],
}

const REPORT: (&str, &str, &str) = (
    "/.stuffcloud/report",
    "Report this site",
    "Diese Seite melden",
);

const PAGES: [Page; 5] = [
    // The answer for every name that is not served here, whatever the reason. No link: it would lead back here.
    Page {
        snippet: "unknown",
        status: "404",
        english: ("Nothing here", "There is no site at this address."),
        german: (
            "Hier ist nichts",
            "Unter dieser Adresse gibt es keine Seite.",
        ),
        links: &[],
    },
    Page {
        snippet: "missing",
        status: "404",
        english: ("Not found", "This site has no such page."),
        german: ("Nicht gefunden", "Diese Seite gibt es hier nicht."),
        links: &[("/", "Start page", "Startseite"), REPORT],
    },
    Page {
        snippet: "worker",
        status: "403",
        english: ("Not allowed", "Sites here cannot install a service worker."),
        german: (
            "Nicht erlaubt",
            "Seiten können hier keinen Service Worker einrichten.",
        ),
        links: &[],
    },
    Page {
        snippet: "error",
        status: "{err.status_code}",
        english: ("That did not work", "Please try again later."),
        german: (
            "Das hat nicht geklappt",
            "Bitte später noch einmal versuchen.",
        ),
        links: &[],
    },
    Page {
        snippet: "interstitial",
        status: "200",
        english: (
            "This site was made by a user",
            "It does not belong to the operator of this server, and nobody has checked it. Do not enter passwords or payment details here.",
        ),
        german: (
            "Diese Seite stammt von einem Nutzer",
            "Sie gehört nicht zum Betreiber dieses Servers, und niemand hat sie geprüft. Gib hier keine Passwörter oder Zahlungsdaten ein.",
        ),
        links: &[("", "Continue to the site", "Weiter zur Seite"), REPORT],
    },
];

impl Page {
    fn section(&self, german: bool) -> String {
        let (heading, text) = if german { self.german } else { self.english };
        let level = if german { "h2" } else { "h1" };
        let mut html = format!(
            "\t\t<section{}>\n\t\t<{level}>{heading}</{level}>\n\t\t<p>{text}</p>\n",
            if german { " lang=\"de\"" } else { "" }
        );
        for (address, link_english, link_german) in self.links {
            let link = if german { link_german } else { link_english };
            let _ = writeln!(html, "\t\t<p><a href=\"{address}\">{link}</a></p>");
        }
        html.push_str("\t\t</section>\n");
        html
    }

    /// The document. `respond` takes braces for placeholders, so there are none in it: styles are attributes.
    fn html(&self) -> String {
        format!(
            "\t\t<!DOCTYPE html>
\t\t<html lang=\"en\">
\t\t<head>
\t\t<meta charset=\"utf-8\">
\t\t<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">
\t\t<meta name=\"color-scheme\" content=\"light dark\">
\t\t<title>{}</title>
\t\t</head>
\t\t<body style=\"font: 1.125rem/1.6 system-ui, sans-serif; max-width: 36rem; margin: 4rem auto; padding: 0 1.5rem\">
\t\t<main>
{}{}\t\t</main>
\t\t</body>
\t\t</html>
",
            self.english.0,
            self.section(false),
            self.section(true),
        )
    }
}

/// The pages stuffcloud writes itself on a site address (section 6.4). `edge` writes those with a form.
fn platform_pages() -> String {
    let mut text = format!(
        "
# The pages of stuffcloud on a site address. They hold nothing of the request.
(stuffcloud_page) {{
{}	header {{
		Content-Type \"text/html; charset=utf-8\"
		-Server
		-Content-Disposition
		-Etag
		-Last-Modified
	}}
}}
",
        header_block(HeaderSet::Page, "\t")
    );
    for page in PAGES {
        let _ = write!(
            text,
            "
(stuffcloud_page_{}) {{
	import stuffcloud_page
	respond <<HTML
{}		HTML {}
}}
",
            page.snippet,
            page.html(),
            page.status
        );
    }
    text
}

/// A pattern for these extensions. Each letter in both cases, because the case folding of the pattern language also takes
/// letters outside ASCII, which [`crate::content_type::ContentRule::of`] does not.
fn extension_pattern(extensions: &[&str]) -> String {
    let either = |extension: &&str| -> String {
        extension
            .chars()
            .map(|char| match char.to_ascii_uppercase() {
                upper if upper == char => char.to_string(),
                upper => format!("[{char}{upper}]"),
            })
            .collect()
    };
    let alternatives: Vec<String> = extensions.iter().map(either).collect();
    format!("\\.({})$", alternatives.join("|"))
}

/// How a file is served on a site of `class`: the type and `inline`, `download` or `refuse`.
fn served(content_type: &'static str, delivery: Delivery) -> (&'static str, &'static str) {
    match delivery {
        Delivery::Inline => (content_type, "inline"),
        Delivery::Text => (PLAIN_TEXT, "inline"),
        Delivery::Download => (content_type, "download"),
        Delivery::Refuse => (content_type, "refuse"),
    }
}

/// The snippet that serves the files of a site: which file, its type, its headers, its bytes.
fn files(class: SiteClass) -> String {
    let set = match class {
        SiteClass::Anonymous => HeaderSet::SiteAnonymous,
        SiteClass::Account => HeaderSet::SiteAccount,
    };
    let mut types = String::new();
    for rule in CONTENT_RULES {
        let (content_type, how) = served(rule.content_type, rule.delivery(class));
        let _ = writeln!(
            types,
            "\t\t~{} \"{content_type}\" {how}",
            extension_pattern(rule.extensions)
        );
    }
    let (content_type, how) = served(OTHER.content_type, OTHER.delivery(class));
    let headers = header_block(set, "\t").replace(FRAME_ANCESTORS, "{args[1]}");
    format!(
        "
# The files of a site of class `{name}`: <directory of the sites> <who may frame it> <Cache-Control>.
(stuffcloud_files_{name}) {{
	root {{args[0]}}/{BASE}/{NAME}

	# An address with a slash at the end is the index.html there; without the slash it is sent on to it.
	@folder path */
	uri @folder path_regexp /$ /index.html
	@nothing not file {{path}} {{path}}/index.html
	handle @nothing {{
		import stuffcloud_page_missing
	}}

	map {{http.request.uri.path}} {{stuffcloud.type}} {{stuffcloud.how}} {{
{types}		default \"{content_type}\" {how}
	}}
	@refused {{
		file {{path}}
		vars {{stuffcloud.how}} refuse
	}}
	handle @refused {{
		import stuffcloud_page_missing
	}}

{headers}	# Set at the end: the file server takes it off the answer to an impossible range.
	header {{
		Cache-Control \"{{args[2]}}\"
		defer
	}}
	@redirect not file {{path}}
	handle @redirect {{
		route {{
			uri path_regexp ^/+ /
			uri path_regexp $ /
			redir {{http.request.uri}} 308
		}}
	}}
	header Content-Type {{stuffcloud.type}}
	@download vars {{stuffcloud.how}} download
	header @download Content-Disposition attachment
	encode zstd gzip
	file_server
}}
",
        name = class_name(class)
    )
}

const EDGE: &str = "
# To `edge`: <its address for this listener> <the path>. It learns the listener from that port and the client from the
# one address in X-Forwarded-For; every such header of the client is gone by then. The path is written out, because Caddy
# compares a cleaned one (`/x/../`, `%2f`, upper case) and would pass on what the client sent. The query stays.
(stuffcloud_edge) {
	request_body {
		max_size 64KB
	}
	rewrite * {args[1]}
	reverse_proxy {args[0]} {
		header_up X-Forwarded-For {client_ip}
	}
}
";

/// The routes of `edge`: the name of the matcher, the methods, the path.
const EDGE_ROUTES: [(&str, &str, &str); 3] = [
    ("report", "GET POST", "/.stuffcloud/report"),
    ("unlock", "POST", "/.stuffcloud/unlock"),
    ("view", "POST", "/.stuffcloud/view"),
];

fn edge_routes() -> String {
    let mut text = String::new();
    for (name, methods, path) in EDGE_ROUTES {
        let _ = write!(
            text,
            "	@{name} {{
		method {methods}
		path {path}
	}}
	handle @{name} {{
		import stuffcloud_edge {{args[0]}} {path}
	}}
"
        );
    }
    text
}

/// The parts of a site that do not depend on its kind.
fn site_parts() -> String {
    let edge_routes = edge_routes();
    format!(
        "
# What comes first on every site: <address of edge>.
(stuffcloud_site_first) {{
	# ADR 0032. The browser sends this header for the script of a service worker, and pages cannot set it.
	@worker header Service-Worker *
	handle @worker {{
		import stuffcloud_page_worker
	}}

	# The routes of `edge`, and nothing else below /.stuffcloud/.
{edge_routes}
	# No upload can have such a name.
	@hidden path_regexp (^|/)\\.
	handle @hidden {{
		import stuffcloud_page_missing
	}}
}}

# The warning before a public site: <directory of the routes>. Shown on every entry from outside, without a cookie.
(stuffcloud_site_interstitial) {{
	header +Vary \"Sec-Fetch-Dest, Sec-Fetch-Site\"
	@entry {{
		header Sec-Fetch-Dest document
		header Sec-Fetch-Site *
		not header Sec-Fetch-Site same-origin
		not file {{
			root {{args[0]}}
			try_files /{BASE}/{NO_INTERSTITIAL}
		}}
	}}
	handle @entry {{
		import stuffcloud_page_interstitial
	}}
}}

# `edge` decides about each request: <its address>. It answers 2xx to let the visitor pass, everything else is the
# answer. Not running, it lets nobody pass.
(stuffcloud_site_protected) {{
	forward_auth {{args[0]}} {{
		uri /authorize?
		header_up X-Forwarded-For {{client_ip}}
	}}
}}
"
    )
}

/// The name in the certificate of the tunnel listener, the same for every instance. `.internal` is reserved for private
/// use, so no public certificate authority gives a certificate for it to somebody else (ADR 0051).
const TUNNEL_NAME: &str = "tunnel.stuffcloud.internal";

/// The certificate of the tunnel listener, and the version of TLS on its whole port.
fn tunnel_tls() -> String {
    format!(
        "
# The certificate that the tunnel connector checks (ADR 0051), from a certificate authority of its own that Caddy keeps in
# its storage and that signs nothing else. The connector gets the file `root.crt` of it and expects the name below. The
# listener has two blocks, because the connector asks for this name while `Host` is that of the site:
#   https://{TUNNEL_NAME}:<port>   import stuffcloud_tunnel_tls, then stuffcloud_sites_tunnel
#   https://:<port>                              import stuffcloud_tunnel_tls_other, then stuffcloud_sites_tunnel
(stuffcloud_tunnel_tls) {{
	tls {{
		protocols tls1.3
		issuer internal {{
			ca stuffcloud-tunnel
		}}
	}}
}}

# For whoever asks for another name, or for none. No certificate comes from here, but Caddy presents one that it has for
# another listener, and without this it would speak TLS 1.2 there.
(stuffcloud_tunnel_tls_other) {{
	tls {{
		protocols tls1.3
	}}
}}
"
    )
}

/// The snippet of all sites on a listener.
fn sites(listener: Listener) -> String {
    let name = listener.name();
    let (arguments, who) = match listener {
        Listener::Lan => (
            " <origin of the app>",
            "every site; the app may frame it for its preview",
        ),
        Listener::Tunnel => (
            "",
            "public sites only; every other name gets the same answer",
        ),
    };
    let mut kinds = String::new();
    for kind in SiteKind::ALL {
        if listener.serves(kind) {
            kinds.push_str(&site(listener, kind));
        }
    }
    format!(
        "
# The sites on the {name} listener ({who}):
#   import stuffcloud_sites_{name} <directory of the sites> <directory of the routes> <address of edge>{arguments}
(stuffcloud_sites_{name}) {{
	route {{
		header {{
			-Server
			-Via
			defer
		}}
		request_header -X-Forwarded-*
		request_header -Forwarded
		request_header -X-Real-Ip
		request_header -True-Client-Ip
		request_header -Cf-*

		@site vars_regexp site {{http.request.host}} ^([a-z0-9-]+)\\.([a-z0-9-]+(?:\\.[a-z0-9-]+)*)$
		handle @site {{
			route {{
{kinds}			}}
		}}
		import stuffcloud_page_unknown
	}}
	handle_errors {{
		import stuffcloud_page_error
	}}
}}
"
    )
}

/// The first label of the host and the rest of it.
const NAME: &str = "{http.regexp.site.1}";
const BASE: &str = "{http.regexp.site.2}";

/// The route files of these kinds for the name asked for.
fn route_files(kinds: impl Iterator<Item = SiteKind>) -> String {
    let mut files = String::new();
    for kind in kinds {
        let _ = write!(files, " /{BASE}/{NAME}.{}", kind.suffix());
    }
    files
}

/// What a site of one kind answers on a listener. The order of the parts is the rule.
fn site(listener: Listener, kind: SiteKind) -> String {
    let suffix = kind.suffix();
    let own = route_files(std::iter::once(kind));
    let mut text = format!(
        "\t\t\t\t@{suffix} file {{
\t\t\t\t\troot {{args[1]}}
\t\t\t\t\ttry_files{own}
\t\t\t\t}}
\t\t\t\thandle @{suffix} {{
\t\t\t\t\troute {{
\t\t\t\t\t\t# The slash asks for a directory. A site without files is the same as no site.
\t\t\t\t\t\t@empty not file {{
\t\t\t\t\t\t\troot {{args[0]}}
\t\t\t\t\t\t\ttry_files /{BASE}/{NAME}/
\t\t\t\t\t\t}}
\t\t\t\t\t\thandle @empty {{
\t\t\t\t\t\t\timport stuffcloud_page_unknown
\t\t\t\t\t\t}}
"
    );
    if listener == Listener::Tunnel {
        let internal = route_files(
            SiteKind::ALL
                .into_iter()
                .filter(|other| other.visibility() == Visibility::Internal),
        );
        let _ = write!(
            text,
            "\t\t\t\t\t\t# Two files for one site, one of them internal: the internet gets nothing.
\t\t\t\t\t\t@contradiction file {{
\t\t\t\t\t\t\troot {{args[1]}}
\t\t\t\t\t\t\ttry_files{internal}
\t\t\t\t\t\t}}
\t\t\t\t\t\thandle @contradiction {{
\t\t\t\t\t\t\timport stuffcloud_page_unknown
\t\t\t\t\t\t}}
"
        );
    }
    text.push_str("\t\t\t\t\t\timport stuffcloud_site_first {args[2]}\n");
    if kind.visibility() == Visibility::Public {
        text.push_str("\t\t\t\t\t\timport stuffcloud_site_interstitial {args[1]}\n");
    }
    if kind.protected() {
        text.push_str("\t\t\t\t\t\timport stuffcloud_site_protected {args[2]}\n");
    }
    let ancestors = match listener {
        Listener::Lan => "'self' {args[3]}",
        Listener::Tunnel => "'self'",
    };
    let class = class_name(kind.class());
    let (_, cache) = if kind.protected() {
        NO_STORE
    } else {
        REVALIDATE
    };
    let _ = write!(
        text,
        "\t\t\t\t\t\timport stuffcloud_files_{class} {{args[0]}} \"{ancestors}\" \"{cache}\"
\t\t\t\t\t}}
\t\t\t\t}}
"
    );
    text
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
