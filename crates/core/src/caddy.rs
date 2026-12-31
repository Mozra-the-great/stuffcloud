//! The part of the Caddy configuration that is a rule of stuffcloud, as text (ADR 0049).
//!
//! `docker/caddy/serving.caddy` is this text (`stuffcloud-app caddyfile`; a test here fails when the
//! file is stale). It holds snippets: a Caddyfile brings the addresses and the listeners and
//! imports them. Nothing in it depends on the state of an instance.

use std::fmt::Write as _;

use crate::client_ip::{FORWARDING_HEADERS, UNKNOWN_PROXY_MARK};
use crate::content_type::{CONTENT_RULES, Delivery, OTHER, PLAIN_TEXT};
use crate::headers::{FRAME_ANCESTORS, HeaderSet, NO_STORE, REVALIDATE, STRICT_TRANSPORT_SECURITY};
use crate::hosting::{SiteClass, Visibility};
use crate::platform_page::{PAGES, Page, UNLOCK_PATH};
use crate::read_once::{FRONT_PATH, TEXT_HEADER, VIEW_PATH};
use crate::site_route::{Guard, NO_INTERSTITIAL, SiteKind};

/// The whole file.
#[must_use]
pub fn serving() -> String {
    let mut text = String::from(HEAD);
    text.push_str(&app());
    text.push_str(&platform_pages());
    for class in [
        SiteClass::Anonymous,
        SiteClass::Account,
        SiteClass::Text,
        SiteClass::PicturedText,
    ] {
        text.push_str(&files(class));
    }
    text.push_str(EDGE);
    for class in [SiteClass::Text, SiteClass::PicturedText] {
        text.push_str(&once(class));
    }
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
        SiteClass::Text => "text",
        SiteClass::PicturedText => "text_pictures",
    }
}

const HEAD: &str = "\
# Generated from crates/core/src/caddy.rs, do not edit:
#   cargo run -q -p stuffcloud-app -- caddyfile > docker/caddy/serving.caddy
# The header sets are those of docs/security/hosting.md, section 6. ADR 0049 says how it fits together.
#
# What it cannot set itself, the global options of the Caddyfile that imports it have to, or `edge` cannot do its work (ADR 0060):
#   servers <address of the tunnel listener> {
#       trusted_proxies static <address of the tunnel connector>
#       client_ip_headers <the header in which the tunnel names the client>
#       timeouts {
#           read_body 10s
#       }
#   }
# Without the first two everybody on the internet looks like one client, and nobody is slowed down for guessing. The third
# ends requests that send their body drop by drop; the LAN listener needs more time, because uploads go through it.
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
    let mut unforwarded = String::new();
    for name in FORWARDING_HEADERS {
        // Writing to a `String` cannot fail.
        let _ = writeln!(unforwarded, "\t\t\theader !{name}");
    }
    let names = FORWARDING_HEADERS.join("|");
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

		# Whether `app` can believe the address that it gets (ADR 0083). Caddy names the peer in X-Forwarded-For, and keeps what the peer
		# wrote there only when it is one of the `trusted_proxies`. So of another proxy in front of this one `app` would see nothing but
		# its address, and take everybody behind it for a client in the local network. Whatever is neither of these two gets the mark:
		# a trusted proxy that names its client, and a request that no proxy says anything about. A name counts only when it reaches `app`:
		# an empty one says nothing, and Caddy drops every header that `Connection` lists before it sends the request on.
		@named {{
			vars trusted_proxy true
			header_regexp X-Forwarded-For [0-9A-Fa-f:]
			not header_regexp Connection (?i)({names})
		}}
		@direct {{
{unforwarded}		}}
		route {{
			reverse_proxy @named {{args[1]}} {{
				header_up -{UNKNOWN_PROXY_MARK}
			}}
			reverse_proxy @direct {{args[1]}} {{
				header_up -{UNKNOWN_PROXY_MARK}
			}}
			# With `header_up` and not before, so that no `Connection` header of the request takes it away.
			reverse_proxy {{args[1]}} {{
				header_up {UNKNOWN_PROXY_MARK} 1
			}}
		}}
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

/// A page as the body of a heredoc: Caddy takes this indentation off again.
fn indented(page: &Page<'_>) -> String {
    let mut text = String::new();
    for line in page.html().lines() {
        let _ = writeln!(text, "\t\t{line}");
    }
    text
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
    for (snippet, status, page) in PAGES {
        let html = indented(&page);
        let _ = write!(
            text,
            "
(stuffcloud_page_{snippet}) {{
	import stuffcloud_page
	respond <<HTML
{html}		HTML {status}
}}
"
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

/// The headers of the files of a site.
const fn header_set(class: SiteClass) -> HeaderSet {
    match class {
        SiteClass::Anonymous => HeaderSet::SiteAnonymous,
        SiteClass::Account => HeaderSet::SiteAccount,
        SiteClass::Text => HeaderSet::SiteText,
        SiteClass::PicturedText => HeaderSet::SiteTextPictures,
    }
}

/// The snippet that serves the files of a site: which file, its type, its headers, its bytes.
fn files(class: SiteClass) -> String {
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
    let headers = header_block(header_set(class), "\t").replace(FRAME_ANCESTORS, "{args[1]}");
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
	# The whole form is here before `edge` hears of it, so a client that sends it drop by drop keeps no place there.
	reverse_proxy {args[0]} {
		header_up X-Forwarded-For {client_ip}
		request_buffers 64KB
		transport http {
			response_header_timeout 20s
		}
	}
}
";

/// The snippet that sends a text that can be read once, after `edge` has said yes (ADR 0074).
fn once(class: SiteClass) -> String {
    let (_, cache) = NO_STORE;
    let headers = header_block(header_set(class), "\t\t\t\t").replace(FRAME_ANCESTORS, "{args[2]}");
    format!(
        "
# A text of class `{name}` that can be read once: <directory of the sites> <address of edge> <who may frame it>. `edge` answers the form of
# the page that asks. With 200 it has noted that the text is read, and names the directory of the text; Caddy sends the page in it, whole
# and once. The header is believed in the one form that it can have.
(stuffcloud_once_{name}) {{
	request_body {{
		max_size 64KB
	}}
	rewrite * {VIEW_PATH}
	reverse_proxy {{args[1]}} {{
		header_up X-Forwarded-For {{client_ip}}
		request_buffers 64KB
		transport http {{
			response_header_timeout 20s
		}}
		@yes status 200
		handle_response @yes {{
			@text vars_regexp text {{rp.header.{TEXT_HEADER}}} ^[0-9a-f]{{32}}$
			handle @text {{
				# The answer has the page and no part of it, whatever the visitor asks for: there is no second one.
				method GET
				request_header -Range
				request_header -If-*
				root {{args[0]}}/{BASE}/{NAME}
				rewrite /{{http.regexp.text.0}}/index.html
{headers}				header {{
					Cache-Control \"{cache}\"
					-Etag
					-Last-Modified
					-Accept-Ranges
					defer
				}}
				header Content-Type \"text/html; charset=utf-8\"
				encode zstd gzip
				file_server
			}}
			error 502
		}}
	}}
}}
",
        name = class_name(class)
    )
}

/// The routes of `edge`: the name of the matcher, the methods, the path.
const EDGE_ROUTES: [(&str, &str, &str); 2] = [
    ("report", "GET POST", "/.stuffcloud/report"),
    ("unlock", "POST", UNLOCK_PATH),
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
		transport http {{
			response_header_timeout 20s
		}}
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
			-{TEXT_HEADER}
			defer
		}}
		request_header -X-Forwarded-*
		request_header -Forwarded
		request_header -X-Real-Ip
		request_header -True-Client-Ip
		request_header -Cf-*
		# Only `edge` says which text is read, and only to Caddy.
		request_header -{TEXT_HEADER}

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
    let once = kind.guard() == Guard::Once;
    let mut text = format!(
        "\t\t\t\t@{suffix} file {{
\t\t\t\t\troot {{args[1]}}
\t\t\t\t\ttry_files{own}
\t\t\t\t}}
\t\t\t\thandle @{suffix} {{
\t\t\t\t\troute {{
"
    );
    // A text that was read has no files any more, and `edge` still says so.
    if !once {
        let _ = write!(
            text,
            "\t\t\t\t\t\t# The slash asks for a directory. A site without files is the same as no site.
\t\t\t\t\t\t@empty not file {{
\t\t\t\t\t\t\troot {{args[0]}}
\t\t\t\t\t\t\ttry_files /{BASE}/{NAME}/
\t\t\t\t\t\t}}
\t\t\t\t\t\thandle @empty {{
\t\t\t\t\t\t\timport stuffcloud_page_unknown
\t\t\t\t\t\t}}
"
        );
    }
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
    let ancestors = match listener {
        Listener::Lan => "'self' {args[3]}",
        Listener::Tunnel => "'self'",
    };
    let class = class_name(kind.class());
    if once {
        let _ = write!(
            text,
            "\t\t\t\t\t\t@view {{
\t\t\t\t\t\t\tmethod POST
\t\t\t\t\t\t\tpath {VIEW_PATH}
\t\t\t\t\t\t}}
\t\t\t\t\t\thandle @view {{
\t\t\t\t\t\t\timport stuffcloud_once_{class} {{args[0]}} {{args[2]}} \"{ancestors}\"
\t\t\t\t\t\t}}
"
        );
    }
    text.push_str("\t\t\t\t\t\timport stuffcloud_site_first {args[2]}\n");
    if kind.visibility() == Visibility::Public {
        text.push_str("\t\t\t\t\t\timport stuffcloud_site_interstitial {args[1]}\n");
    }
    if once {
        // No file has a path here, so none can be asked for.
        let _ = write!(
            text,
            "\t\t\t\t\t\t@front path /
\t\t\t\t\t\thandle @front {{
\t\t\t\t\t\t\timport stuffcloud_edge {{args[2]}} {FRONT_PATH}
\t\t\t\t\t\t}}
"
        );
    }
    if kind.guard() != Guard::None {
        text.push_str("\t\t\t\t\t\timport stuffcloud_site_protected {args[2]}\n");
    }
    if once {
        text.push_str("\t\t\t\t\t\timport stuffcloud_page_missing\n");
    } else {
        let (_, cache) = if kind.guard() == Guard::None {
            REVALIDATE
        } else {
            NO_STORE
        };
        let _ = writeln!(
            text,
            "\t\t\t\t\t\timport stuffcloud_files_{class} {{args[0]}} \"{ancestors}\" \"{cache}\""
        );
    }
    text.push_str("\t\t\t\t\t}\n\t\t\t\t}\n");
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
        let (_before, text) = text.split_once("(stuffcloud_app) {").unwrap();
        let (text, _after) = text.split_once("\n}\n").unwrap();
        for (name, value) in HeaderSet::App.headers() {
            let line = format!("\t\t\t{name} \"{value}\"\n");
            assert_eq!(text.matches(&line).count(), 2, "{name}");
        }
    }
}
