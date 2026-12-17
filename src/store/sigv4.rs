// SPDX-License-Identifier: GPL-3.0-only
//! AWS Signature Version 4 for S3 requests the way Garage and other S3
//! servers take them: path-style URLs, the headers `host`,
//! `x-amz-content-sha256` and `x-amz-date` signed, the body hashed, or
//! for parts of a large upload, which never pass through here, not.

use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

const ALGORITHM: &str = "AWS4-HMAC-SHA256";
const SIGNED_HEADERS: &str = "host;x-amz-content-sha256;x-amz-date";
/// What `x-amz-content-sha256` says of a body that is not hashed.
const UNSIGNED_PAYLOAD: &str = "UNSIGNED-PAYLOAD";

/// The key that signs, and the region it signs for.
pub struct Signer<'a> {
    pub access_key: &'a str,
    pub secret_key: &'a str,
    pub region: &'a str,
}

/// A request as it is signed. `path` and `query` are not encoded yet:
/// [`encoded_path`] and [`encoded_query`] make the URL from them.
pub struct Request<'a> {
    pub method: &'a str,
    pub host: &'a str,
    pub path: &'a str,
    pub query: &'a [(&'a str, &'a str)],
    pub body: &'a [u8],
    /// `YYYYMMDDTHHMMSSZ`, UTC.
    pub time: &'a str,
}

impl Signer<'_> {
    /// The headers that make `request` signed, as (name, value).
    pub fn headers(&self, request: &Request) -> [(&'static str, String); 3] {
        self.headers_for(request, hex(&Sha256::digest(request.body)))
    }

    /// The headers that make `request` signed, its body not: S3 takes
    /// that over HTTPS. For bodies too large to hash first.
    #[cfg_attr(
        not(any(test, target_arch = "wasm32")),
        expect(dead_code, reason = "only the browser uploads in parts")
    )]
    pub fn headers_unsigned(&self, request: &Request) -> [(&'static str, String); 3] {
        self.headers_for(request, UNSIGNED_PAYLOAD.to_owned())
    }

    fn headers_for(&self, request: &Request, body_hash: String) -> [(&'static str, String); 3] {
        let date = &request.time[..8];
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let canonical = canonical_request(request, &body_hash);
        let to_sign = format!(
            "{ALGORITHM}\n{}\n{scope}\n{}",
            request.time,
            hex(&Sha256::digest(canonical.as_bytes()))
        );
        let signature = hex(&hmac(&self.signing_key(date), to_sign.as_bytes()));
        let authorization = format!(
            "{ALGORITHM} Credential={}/{scope}, SignedHeaders={SIGNED_HEADERS}, Signature={signature}",
            self.access_key
        );
        [
            ("authorization", authorization),
            ("x-amz-content-sha256", body_hash),
            ("x-amz-date", request.time.to_owned()),
        ]
    }

    fn signing_key(&self, date: &str) -> Vec<u8> {
        let key = format!("AWS4{}", self.secret_key);
        [date, self.region, "s3", "aws4_request"]
            .iter()
            .fold(key.into_bytes(), |key, part| hmac(&key, part.as_bytes()))
    }
}

/// `path` with everything but unreserved characters and `/` encoded.
pub fn encoded_path(path: &str) -> String {
    encode(path, true)
}

/// `query` encoded and sorted, as both the URL and the signature want it.
pub fn encoded_query(query: &[(&str, &str)]) -> String {
    let mut pairs: Vec<String> = query
        .iter()
        .map(|(name, value)| format!("{}={}", encode(name, false), encode(value, false)))
        .collect();
    pairs.sort();
    pairs.join("&")
}

fn canonical_request(request: &Request, body_hash: &str) -> String {
    format!(
        "{}\n{}\n{}\nhost:{}\nx-amz-content-sha256:{body_hash}\nx-amz-date:{}\n\n{SIGNED_HEADERS}\n{body_hash}",
        request.method,
        encoded_path(request.path),
        encoded_query(request.query),
        request.host,
        request.time,
    )
}

fn encode(text: &str, keep_slash: bool) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                char::from(b).to_string()
            }
            b'/' if keep_slash => "/".to_owned(),
            _ => format!("%{b:02X}"),
        })
        .collect()
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut mac = Hmac::<Sha256>::new_from_slice(key).expect("HMAC takes keys of any length");
    mac.update(data);
    mac.finalize().into_bytes().to_vec()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIGNER: Signer = Signer {
        access_key: "GKexampleaccesskey",
        secret_key: "examplesecretkeyexamplesecretkey",
        region: "garage",
    };

    struct Case {
        method: &'static str,
        host: &'static str,
        path: &'static str,
        query: &'static [(&'static str, &'static str)],
        body: &'static [u8],
        signature: &'static str,
    }

    /// The signatures are botocore's for the same requests.
    #[test]
    fn signatures_match_botocore() {
        let cases = [
            Case {
                method: "GET",
                host: "objs.m11s.de",
                path: "/shared/dir/a,aff",
                query: &[],
                body: b"",
                signature: "524827271adb3a925c29f140fcafac4556b0af37759e13582f3d6d0d787d622c",
            },
            Case {
                method: "PUT",
                host: "objs.m11s.de",
                path: "/shared/dir/a,aff",
                query: &[],
                body: b"Draw",
                signature: "77190b06ad5918a64c327c99c8f2ec44a36a9038aa9c5f9ccc2e4a61fb5d7975",
            },
            Case {
                method: "GET",
                host: "objs.m11s.de",
                path: "/shared",
                query: &[("list-type", "2"), ("prefix", "dir/"), ("delimiter", "/")],
                body: b"",
                signature: "ace19b5292cfafbeba38794b5b6def2933edd81b82da57c553814ecc7275b9cf",
            },
            Case {
                method: "HEAD",
                host: "objs.m11s.de",
                path: "/shared/Noten/Ode an die Freude ä.ly",
                query: &[],
                body: b"",
                signature: "140f9d43fba6eb1a7bfe36df39967e0388a5a816650bf264376b745249631cb1",
            },
            Case {
                method: "DELETE",
                host: "localhost:9000",
                path: "/shared/x~y_z-1.ly",
                query: &[],
                body: b"",
                signature: "c0c93ad1a3820bac0af3a31c5ce7397b033107cec95bae2ea008a75022677bed",
            },
        ];
        for case in cases {
            let request = Request {
                method: case.method,
                host: case.host,
                path: case.path,
                query: case.query,
                body: case.body,
                time: "20261213T223005Z",
            };
            let [(_, authorization), _, _] = SIGNER.headers(&request);
            assert!(
                authorization.ends_with(&format!("Signature={}", case.signature)),
                "{} {}: {authorization}",
                case.method,
                case.path
            );
        }
    }

    /// The signature of an independent SigV4 implementation for the
    /// same request; it gives the vectors above too.
    #[test]
    fn unsigned_bodies_are_signed_as_such() {
        let request = Request {
            method: "PUT",
            host: "objs.m11s.de",
            path: "/shared/big.iso",
            query: &[("partNumber", "3"), ("uploadId", "abc-123")],
            body: b"",
            time: "20261213T223005Z",
        };
        let [(_, authorization), (_, content), _] = SIGNER.headers_unsigned(&request);
        assert_eq!(content, "UNSIGNED-PAYLOAD");
        assert!(
            authorization.ends_with(
                "Signature=83fc283ee8478828ec4df5402e3715f27701e34c834d21995b8bd2a19c13d20a"
            ),
            "{authorization}"
        );
    }

    #[test]
    fn urls_are_encoded_like_the_signature() {
        let cases = [
            ("/shared/dir/a,aff", "/shared/dir/a%2Caff"),
            ("/shared/Ode ä.ly", "/shared/Ode%20%C3%A4.ly"),
            ("/shared/x~y_z-1.ly", "/shared/x~y_z-1.ly"),
        ];
        for (path, want) in cases {
            assert_eq!(encoded_path(path), want, "{path}");
        }
        assert_eq!(
            encoded_query(&[("prefix", "a b/"), ("delimiter", "/"), ("list-type", "2")]),
            "delimiter=%2F&list-type=2&prefix=a%20b%2F"
        );
    }
}
