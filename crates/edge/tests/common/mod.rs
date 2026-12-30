//! One side of `edge` with a real listener.

use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use stuffcloud_core::csrf::Scheme;
use stuffcloud_core::site_pass::{PassKey, PasswordVersion};
use stuffcloud_edge::config::Config;
use stuffcloud_edge::server::{Limits, serve};
use stuffcloud_edge::service::Service;
use stuffcloud_edge_db::{Contents, DatedKey, Mark, Password, ProtectedSite, Side, write};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tracing_subscriber::filter::LevelFilter;

/// The longest that a test waits for something that has to happen.
pub(crate) const SOON: Duration = Duration::from_secs(10);

/// Asks for the one site in the file.
pub(crate) const ASK: &str = "GET /authorize HTTP/1.1\r\nHost: open.example.org\r\n\r\n";

/// Writes the file: one public site, with a hash that no password fits.
pub(crate) fn fill(directory: &Path) {
    let contents = Contents {
        mark: Mark([1; 16]),
        sites: vec![ProtectedSite {
            host: "open.example.org".to_owned(),
            public: true,
            password: Some(Password {
                hash: "no hash".to_owned(),
                version: PasswordVersion([1; 16]),
            }),
            once: None,
        }],
        keys: vec![DatedKey {
            key: PassKey::new([1; 32]),
            made_at: 1,
        }],
    };
    write(directory, &contents).unwrap();
}

/// One side with a file of its own.
pub(crate) struct Edge {
    pub(crate) directory: tempfile::TempDir,
    pub(crate) address: SocketAddr,
    pub(crate) stop: watch::Sender<bool>,
    pub(crate) done: JoinHandle<()>,
}

pub(crate) async fn start(limits: Limits) -> Edge {
    let directory = tempfile::tempdir().unwrap();
    fill(directory.path());
    let address: SocketAddr = "127.0.0.1:0".parse().unwrap();
    let config = Config {
        directory: directory.path().to_owned(),
        marks: None,
        reports: None,
        lan: address,
        tunnel: None,
        scheme: Scheme::Https,
        checks: 1,
        level: LevelFilter::DEBUG,
        json: true,
    };
    let listener = TcpListener::bind(address).await.unwrap();
    let address = listener.local_addr().unwrap();
    let (stop, stopped) = watch::channel(false);
    let service = Arc::new(Service::new(Side::Internet, &config));
    Edge {
        directory,
        address,
        stop,
        done: tokio::spawn(serve(listener, service, limits, stopped)),
    }
}

pub(crate) async fn send(address: SocketAddr, text: &str) -> TcpStream {
    let mut stream = TcpStream::connect(address).await.unwrap();
    stream.write_all(text.as_bytes()).await.unwrap();
    stream
}

/// Everything until the other end closes, which it has to do soon.
pub(crate) async fn rest(mut stream: TcpStream) -> String {
    let mut bytes = Vec::new();
    let read = tokio::time::timeout(SOON, stream.read_to_end(&mut bytes));
    let _reset = read.await.expect("the connection is closed");
    String::from_utf8(bytes).unwrap()
}
