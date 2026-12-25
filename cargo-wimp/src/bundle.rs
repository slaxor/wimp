// SPDX-License-Identifier: GPL-3.0-only
//! A bundle, `<name>-<version>.wimp`: a gzipped tar with
//! `manifest.json`, `app.js`, `app.wasm` and `icon.svg`, nothing else.
//! A desk reads it with the browser's own gzip and a few lines of tar.

use std::io::Read;

use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;

use crate::manifest::Manifest;

/// What goes into a bundle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bundle {
    pub manifest: Manifest,
    /// The wasm-bindgen glue, `--target web`.
    pub js: Vec<u8>,
    pub wasm: Vec<u8>,
    pub icon: Vec<u8>,
}

const MANIFEST: &str = "manifest.json";
const JS: &str = "app.js";
const WASM: &str = "app.wasm";
const ICON: &str = "icon.svg";

impl Bundle {
    /// The file's name: `rsjson-0.1.0.wimp`.
    pub fn file_name(&self) -> String {
        format!("{}-{}.wimp", self.manifest.name, self.manifest.version)
    }

    /// The bundle's bytes. Entries carry no time, owner or mode of the
    /// machine that made them: the same app makes the same bytes.
    pub fn to_bytes(&self) -> Vec<u8> {
        let manifest = serde_json::to_vec_pretty(&self.manifest).expect("a manifest writes");
        let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::best()));
        for (name, bytes) in [
            (MANIFEST, &manifest),
            (JS, &self.js),
            (WASM, &self.wasm),
            (ICON, &self.icon),
        ] {
            let mut header = tar::Header::new_ustar();
            header.set_size(u64::try_from(bytes.len()).expect("a size"));
            header.set_mode(0o644);
            header.set_mtime(0);
            header.set_cksum();
            tar.append_data(&mut header, name, bytes.as_slice())
                .expect("into memory");
        }
        let gzip = tar.into_inner().expect("into memory");
        gzip.finish().expect("into memory")
    }

    /// The bundle in `bytes`; whatever is missing, unknown or invalid is
    /// an error.
    pub fn from_bytes(bytes: &[u8]) -> Result<Bundle, String> {
        let mut archive = tar::Archive::new(GzDecoder::new(bytes));
        let (mut manifest, mut js, mut wasm, mut icon) = (None, None, None, None);
        let entries = archive
            .entries()
            .map_err(|e| format!("not a bundle: {e}"))?;
        for entry in entries {
            let mut entry = entry.map_err(|e| format!("not a bundle: {e}"))?;
            let name = entry
                .path()
                .map_err(|e| e.to_string())?
                .display()
                .to_string();
            let mut content = Vec::new();
            entry
                .read_to_end(&mut content)
                .map_err(|e| format!("{name}: {e}"))?;
            let slot = match name.as_str() {
                MANIFEST => &mut manifest,
                JS => &mut js,
                WASM => &mut wasm,
                ICON => &mut icon,
                other => return Err(format!("not in a bundle: {other}")),
            };
            *slot = Some(content);
        }
        let missing = |name: &str| format!("{name} is missing");
        let manifest: Manifest =
            serde_json::from_slice(&manifest.ok_or_else(|| missing(MANIFEST))?)
                .map_err(|e| format!("{MANIFEST}: {e}"))?;
        manifest.check()?;
        Ok(Bundle {
            manifest,
            js: js.ok_or_else(|| missing(JS))?,
            wasm: wasm.ok_or_else(|| missing(WASM))?,
            icon: icon.ok_or_else(|| missing(ICON))?,
        })
    }
}

/// `entries` as a gzipped tar, for tests of bundles that are not right.
#[cfg(test)]
fn tar_gz(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut tar = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    for (name, bytes) in entries {
        let mut header = tar::Header::new_ustar();
        header.set_size(u64::try_from(bytes.len()).expect("a size"));
        header.set_cksum();
        tar.append_data(&mut header, name, *bytes)
            .expect("into memory");
    }
    let gzip = tar.into_inner().expect("into memory");
    gzip.finish().expect("into memory")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundle() -> Bundle {
        Bundle {
            manifest: Manifest {
                name: "rsjson".into(),
                title: "rsjson".into(),
                version: "0.1.0".into(),
                description: "JSON".into(),
                opens: vec![".json".into()],
                wants: vec!["files".into()],
            },
            js: b"export default function init() {}".to_vec(),
            wasm: b"\0asm\x01\0\0\0".to_vec(),
            icon: b"<svg/>".to_vec(),
        }
    }

    #[test]
    fn round_trip_and_the_same_bytes_each_time() {
        let bytes = bundle().to_bytes();
        assert_eq!(Bundle::from_bytes(&bytes), Ok(bundle()));
        assert_eq!(bundle().to_bytes(), bytes);
        assert_eq!(bundle().file_name(), "rsjson-0.1.0.wimp");
    }

    #[test]
    fn bundles_that_are_not_right() {
        let manifest = serde_json::to_vec(&bundle().manifest).expect("writes");
        let bad_name = serde_json::to_vec(&Manifest {
            name: "Bad".into(),
            ..bundle().manifest
        })
        .expect("writes");
        let all = |m: &'static [u8]| -> Vec<(&'static str, &'static [u8])> {
            vec![
                (MANIFEST, m),
                (JS, b"js"),
                (WASM, b"wasm"),
                (ICON, b"<svg/>"),
            ]
        };
        let manifest: &'static [u8] = manifest.leak();
        let bad_name: &'static [u8] = bad_name.leak();
        let mut extra = all(manifest);
        extra.push(("notes.txt", b"x"));
        let cases: [(&str, Vec<u8>, &str); 5] = [
            (
                "no icon",
                tar_gz(&all(manifest)[..3]),
                "icon.svg is missing",
            ),
            (
                "no manifest",
                tar_gz(&all(manifest)[1..]),
                "manifest.json is missing",
            ),
            ("another file", tar_gz(&extra), "not in a bundle: notes.txt"),
            (
                "a name a desk refuses",
                tar_gz(&all(bad_name)),
                "name \"Bad\": lower-case letters, digits and -, a letter first",
            ),
            (
                "no gzip",
                b"a text file, not a bundle".to_vec(),
                "not a bundle: invalid gzip header",
            ),
        ];
        for (name, bytes, want) in cases {
            assert_eq!(Bundle::from_bytes(&bytes), Err(want.to_owned()), "{name}");
        }
    }
}
