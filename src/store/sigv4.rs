// SPDX-License-Identifier: GPL-3.0-only
//! AWS Signature Version 4 for S3 requests the way Garage and other S3
//! servers take them: path-style URLs, the headers `host`,
//! `x-amz-content-sha256` and `x-amz-date` signed, the body hashed, or
//! for parts of a large upload, which never pass through here, not.
//! Also URLs that carry their signature for a while, and POST forms
//! whose policy is signed, for someone without the key.

use base64::Engine;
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
        let signature = self.signature(date, &scope, request.time, &canonical);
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

    /// The query that makes `request` a URL anyone can use for
    /// `expires` seconds from `request.time`, without headers: the
    /// request's own query and the signature's fields. The body is not
    /// signed.
    #[cfg_attr(
        not(any(test, target_arch = "wasm32")),
        expect(dead_code, reason = "only the browser lends")
    )]
    pub fn presigned(&self, request: &Request, expires: u32) -> Vec<(String, String)> {
        let date = &request.time[..8];
        let scope = format!("{date}/{}/s3/aws4_request", self.region);
        let mut query: Vec<(String, String)> = request
            .query
            .iter()
            .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
            .collect();
        query.extend(
            [
                ("X-Amz-Algorithm", ALGORITHM.to_owned()),
                ("X-Amz-Credential", format!("{}/{scope}", self.access_key)),
                ("X-Amz-Date", request.time.to_owned()),
                ("X-Amz-Expires", expires.to_string()),
                ("X-Amz-SignedHeaders", "host".to_owned()),
            ]
            .map(|(name, value)| (name.to_owned(), value)),
        );
        let pairs: Vec<(&str, &str)> = query
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect();
        let canonical = format!(
            "{}\n{}\n{}\nhost:{}\n\nhost\n{UNSIGNED_PAYLOAD}",
            request.method,
            encoded_path(request.path),
            encoded_query(&pairs),
            request.host,
        );
        query.push((
            "X-Amz-Signature".to_owned(),
            self.signature(date, &scope, request.time, &canonical),
        ));
        query
    }

    /// The fields of a POST form that puts files into `bucket` under
    /// keys starting with `prefix`, until `expiration` (ISO 8601), signed
    /// at `time`: everything but `key` and `file`.
    #[cfg_attr(
        not(any(test, target_arch = "wasm32")),
        expect(dead_code, reason = "only the browser lends")
    )]
    pub fn post_fields(
        &self,
        time: &str,
        expiration: &str,
        bucket: &str,
        prefix: &str,
    ) -> Vec<(String, String)> {
        let date = &time[..8];
        let credential = format!("{}/{date}/{}/s3/aws4_request", self.access_key, self.region);
        let policy = format!(
            "{{\"expiration\":{},\"conditions\":[{{\"bucket\":{}}},[\"starts-with\",\"$key\",{}],{{\"x-amz-algorithm\":\"{ALGORITHM}\"}},{{\"x-amz-credential\":{}}},{{\"x-amz-date\":\"{time}\"}}]}}",
            json(expiration),
            json(bucket),
            json(prefix),
            json(&credential),
        );
        let policy = base64::engine::general_purpose::STANDARD.encode(policy);
        let signature = hex(&hmac(&self.signing_key(date), policy.as_bytes()));
        [
            ("policy", policy),
            ("x-amz-algorithm", ALGORITHM.to_owned()),
            ("x-amz-credential", credential),
            ("x-amz-date", time.to_owned()),
            ("x-amz-signature", signature),
        ]
        .map(|(name, value)| (name.to_owned(), value))
        .to_vec()
    }

    fn signature(&self, date: &str, scope: &str, time: &str, canonical: &str) -> String {
        let to_sign = format!(
            "{ALGORITHM}\n{time}\n{scope}\n{}",
            hex(&Sha256::digest(canonical.as_bytes()))
        );
        hex(&hmac(&self.signing_key(date), to_sign.as_bytes()))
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

/// `secs` since 1970 as SigV4 wants the time: `YYYYMMDDTHHMMSSZ`.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser lends")
)]
pub fn amz_time(secs: u64) -> String {
    let (y, m, d, hh, mm, ss) = civil(secs);
    format!("{y:04}{m:02}{d:02}T{hh:02}{mm:02}{ss:02}Z")
}

/// `secs` since 1970 as a POST policy wants it: ISO 8601 in UTC.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser lends")
)]
pub fn iso_time(secs: u64) -> String {
    let (y, m, d, hh, mm, ss) = civil(secs);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}.000Z")
}

/// Year, month, day, hours, minutes, seconds: Howard Hinnant's
/// `civil_from_days`.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser lends")
)]
fn civil(secs: u64) -> (u64, u64, u64, u64, u64, u64) {
    let (days, rest) = (secs / 86_400, secs % 86_400);
    let z = days + 719_468;
    let era = z / 146_097;
    let doe = z % 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + u64::from(m <= 2);
    (y, m, d, rest / 3_600, rest % 3_600 / 60, rest % 60)
}

/// `text` as a JSON string.
#[cfg_attr(
    not(any(test, target_arch = "wasm32")),
    expect(dead_code, reason = "only the browser lends")
)]
fn json(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if u32::from(c) < 0x20 => out.push_str(&format!("\\u{:04x}", u32::from(c))),
            c => out.push(c),
        }
    }
    out.push('"');
    out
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
    fn presigned_urls_match_the_aws_example() {
        let signer = Signer {
            access_key: "AKIAIOSFODNN7EXAMPLE",
            secret_key: "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            region: "us-east-1",
        };
        let request = Request {
            method: "GET",
            host: "examplebucket.s3.amazonaws.com",
            path: "/test.txt",
            query: &[],
            body: b"",
            time: "20130524T000000Z",
        };
        let query = signer.presigned(&request, 86_400);
        let names: Vec<&str> = query.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(
            names,
            [
                "X-Amz-Algorithm",
                "X-Amz-Credential",
                "X-Amz-Date",
                "X-Amz-Expires",
                "X-Amz-SignedHeaders",
                "X-Amz-Signature"
            ]
        );
        assert_eq!(
            query.last().map(|(_, v)| v.as_str()),
            Some("aeeed9bbccd4d02ee5c0109b86d86835f995330da4c265957d157751f604d404")
        );
    }

    #[test]
    fn post_policies_are_signed() {
        let signer = Signer {
            access_key: "GK1",
            secret_key: "s3cr3t",
            region: "garage",
        };
        let fields = signer.post_fields(
            "20261218T120000Z",
            "2026-12-18T12:05:00.000Z",
            "shared",
            "projects/noten/",
        );
        let field = |name: &str| {
            fields
                .iter()
                .find(|(n, _)| n == name)
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        assert_eq!(
            field("policy"),
            "eyJleHBpcmF0aW9uIjoiMjAyNi0xMi0xOFQxMjowNTowMC4wMDBaIiwiY29uZGl0aW9ucyI6W3siYnVja2V0Ijoic2hhcmVkIn0sWyJzdGFydHMtd2l0aCIsIiRrZXkiLCJwcm9qZWN0cy9ub3Rlbi8iXSx7IngtYW16LWFsZ29yaXRobSI6IkFXUzQtSE1BQy1TSEEyNTYifSx7IngtYW16LWNyZWRlbnRpYWwiOiJHSzEvMjAyNjEyMTgvZ2FyYWdlL3MzL2F3czRfcmVxdWVzdCJ9LHsieC1hbXotZGF0ZSI6IjIwMjYxMjE4VDEyMDAwMFoifV19"
        );
        assert_eq!(
            field("x-amz-signature"),
            "7c0d8b9727b2ad63449ea792b03de93919941e5c5072b6cbdd179fa6586db72e"
        );
        assert_eq!(
            field("x-amz-credential"),
            "GK1/20261218/garage/s3/aws4_request"
        );
    }

    #[test]
    fn times_come_out_in_utc() {
        let cases = [
            (0, "19700101T000000Z", "1970-01-01T00:00:00.000Z"),
            (951_868_799, "20000229T235959Z", "2000-02-29T23:59:59.000Z"),
            (
                1_797_595_200,
                "20261218T120000Z",
                "2026-12-18T12:00:00.000Z",
            ),
            (
                4_102_444_800,
                "21000101T000000Z",
                "2100-01-01T00:00:00.000Z",
            ),
        ];
        for (secs, amz, iso) in cases {
            assert_eq!(amz_time(secs), amz, "{secs}");
            assert_eq!(iso_time(secs), iso, "{secs}");
        }
    }

    #[test]
    fn json_strings_are_escaped() {
        let cases = [
            ("a/b", r#""a/b""#),
            ("say \"hi\"", r#""say \"hi\"""#),
            ("c:\\", r#""c:\\""#),
            ("\n", r#""\u000a""#),
        ];
        for (text, want) in cases {
            assert_eq!(json(text), want, "{text}");
        }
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
