//! Made-up packages and a channel of them, for the tests here and the
//! server's (by `#[path]`).
#![allow(dead_code)]

use std::collections::BTreeMap;
use std::io::Write;

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

fn tar_zst(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(Vec::new());
    for (name, bytes) in files {
        let mut h = tar::Header::new_gnu();
        h.set_size(bytes.len() as u64);
        h.set_mode(0o644);
        // (set by hand: the crate refuses the names of a hostile package)
        h.as_gnu_mut().unwrap().name[..name.len()].copy_from_slice(name.as_bytes());
        h.set_cksum();
        tar.append(&h, *bytes).unwrap();
    }
    ruzstd::encoding::compress_to_vec(
        tar.into_inner().unwrap().as_slice(),
        ruzstd::encoding::CompressionLevel::Fastest,
    )
}

/// A package with `files` that says `about` of itself.
pub fn conda(files: &[(&str, &[u8])], about: &Value) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let plain =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    zip.start_file("metadata.json", plain).unwrap();
    zip.write_all(b"{\"conda_pkg_format_version\": 2}").unwrap();
    zip.start_file("pkg-x-1.0-b_0.tar.zst", plain).unwrap();
    zip.write_all(&tar_zst(files)).unwrap();
    zip.start_file("info-x-1.0-b_0.tar.zst", plain).unwrap();
    let about = serde_json::to_vec(about).unwrap();
    zip.write_all(&tar_zst(&[("info/about.json", &about)]))
        .unwrap();
    zip.finish().unwrap().into_inner()
}

/// A channel's files, by their addresses.
#[derive(Clone, Default)]
pub struct Channel {
    pub files: BTreeMap<String, Vec<u8>>,
    entries: serde_json::Map<String, Value>,
}

impl Channel {
    /// Puts a package there: `needs` as conda writes them.
    pub fn put(&mut self, at: &str, name: &str, version: &str, needs: &[&str], package: Vec<u8>) {
        let file = format!("{name}-{version}-b_0.conda");
        let sha: String = Sha256::digest(&package)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        self.entries.insert(
            file.clone(),
            json!({"name": name, "version": version, "build": "b_0", "build_number": 0,
                "depends": needs, "constrains": [], "sha256": sha, "size": package.len(),
                "subdir": "noarch", "noarch": "generic"}),
        );
        self.files.insert(format!("{at}/noarch/{file}"), package);
        let index = json!({"info": {"subdir": "noarch"}, "packages": {},
            "packages.conda": self.entries, "repodata_version": 1});
        self.files.insert(
            format!("{at}/noarch/repodata.json"),
            serde_json::to_vec(&index).unwrap(),
        );
    }

    /// What prefix.dev's API says of its packages: `about` for each name.
    pub fn describe(&mut self, about: &[(&str, &str)]) {
        let page: Vec<Value> = (about.iter())
            .map(|(name, summary)| json!({"name": name, "summary": summary}))
            .collect();
        let said = json!({"data": {"channel": {"packages": {"page": page}}}});
        self.files.insert(
            "https://prefix.dev/api/graphql".into(),
            serde_json::to_vec(&said).unwrap(),
        );
    }
}
