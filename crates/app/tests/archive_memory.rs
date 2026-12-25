//! The memory of a large archive (#52, ADR 0065): `app` unpacks far more than it may hold. A process of its own, because the peak is
//! counted for the whole of it, and Linux only, which is what says it.

#![cfg(target_os = "linux")]
#![expect(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    clippy::arithmetic_side_effects,
    reason = "test code: a panic is a failed test, and the helpers outside #[test] functions are test code too"
)]

#[path = "integration/common.rs"]
#[expect(dead_code, reason = "the integration tests use the rest of it")]
mod common;
#[path = "integration/hosted.rs"]
#[expect(dead_code, reason = "the integration tests use the rest of it")]
mod hosted;

use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::pin::Pin;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes};
use axum::http::Method;
use hyper::body::Frame;
use serde_json::json;
use stuffcloud_core::path::SafeRelPath;
use stuffcloud_core::zip::{DosTime, EntryName, ZipWriter};

use hosted::{GARDEN, Hosted};

/// A file that is sent in pieces, never held as a whole.
struct Sent(File);

impl hyper::body::Body for Sent {
    type Data = Bytes;
    type Error = std::io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, std::io::Error>>> {
        let mut piece = vec![0; 16 * 1024];
        let read = self.0.read(&mut piece).unwrap();
        piece.truncate(read);
        Poll::Ready((read > 0).then(|| Ok(Frame::data(piece.into()))))
    }
}

/// The most memory that this process had since [`forget_peak`], in bytes.
fn peak() -> u64 {
    let status = std::fs::read_to_string("/proc/self/status").unwrap();
    let line = status
        .lines()
        .find_map(|line| line.strip_prefix("VmHWM:"))
        .unwrap();
    line.trim()
        .strip_suffix(" kB")
        .unwrap()
        .parse::<u64>()
        .unwrap()
        * 1024
}

fn forget_peak() {
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
}

/// 100 files of a megabyte, one of 20, and 2 000 small ones.
#[tokio::test]
async fn a_large_archive_needs_little_memory() {
    const MEGABYTE: usize = 1_000_000;
    const FILES: u64 = 2_102;
    const BYTES: u64 = 120_000_000 + 2_000 * 10 + 2;
    let hosted = Hosted::new().await;
    let quotas = json!({
        "sites_per_account": 5,
        "site_megabytes": 200,
        "site_files": 5_000,
        "site_folders": 5_000,
        "storage_megabytes": 500,
    });
    let path = "/api/v1/settings/quotas";
    let set = hosted.ask(&hosted.root, Method::PUT, path, Some(quotas));
    assert!(set.await.status.is_success());
    hosted.create(GARDEN).await;

    let place = tempfile::tempdir().unwrap();
    let file = place.path().join("site.zip");
    {
        let mut out = BufWriter::new(File::create(&file).unwrap());
        let mut writer = ZipWriter::new(DosTime::EARLIEST);
        let content: Vec<u8> = (0..MEGABYTE)
            .map(|at| (at % 251).to_le_bytes()[0])
            .collect();
        let large = (0..100).map(|number| (format!("large/{number}.bin"), MEGABYTE, 1));
        let small = (0..2_000).map(|number| (format!("d{number}/a.txt"), 10, 1));
        let first = ("index.html".to_owned(), 2, 1);
        let one = ("one.bin".to_owned(), MEGABYTE, 20);
        for (name, size, times) in [first, one].into_iter().chain(large).chain(small) {
            let name = EntryName::from(SafeRelPath::parse(&name).unwrap());
            let (mut entry, header) = writer.begin(name, 0);
            out.write_all(&header).unwrap();
            for _ in 0..times {
                for piece in content[..size].chunks(65_535) {
                    out.write_all(&entry.content(piece)).unwrap();
                }
            }
            out.write_all(&entry.end().unwrap()).unwrap();
        }
        out.write_all(&writer.finish("")).unwrap();
        out.flush().unwrap();
    }
    let length = std::fs::metadata(&file).unwrap().len();
    assert!(length > BYTES);

    forget_peak();
    let before = peak();
    let path = format!("{GARDEN}/archive");
    let body = Body::new(Sent(File::open(&file).unwrap()));
    let mut request = Hosted::upload_request(&hosted.alice, &path, Some(&length.to_string()), body);
    *request.method_mut() = Method::POST;
    let zip = "application/zip".parse().unwrap();
    let _none = request.headers_mut().insert("content-type", zip);
    let reply = hosted.app.send(request).await;
    let more = peak().saturating_sub(before);

    assert_eq!(reply.status, 201, "{}", reply.text());
    let usage = &reply.json()["archive"]["usage"];
    assert_eq!(usage["bytes"], BYTES);
    assert_eq!(usage["files"], FILES);
    assert!(more < 32_000_000, "{more} bytes more at the peak");
}
