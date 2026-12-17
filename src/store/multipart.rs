// SPDX-License-Identifier: GPL-3.0-only
//! Large files to the shared space in parts, as an S3 multipart upload:
//! no file passes whole through memory, and a broken connection costs a
//! part, not the file. Which parts a file has, what of an upload is kept
//! to continue it, even after the page was closed, and the XML S3 wants
//! and gives. No network here.

use super::s3;

const MIB: u64 = 1024 * 1024;
/// Files up to this size go in one request.
pub const ONE_REQUEST: u64 = 16 * MIB;
/// The smallest part; S3 wants at least 5 MiB but for the last.
const SMALLEST_PART: u64 = 64 * MIB;
const _: () = assert!(
    ONE_REQUEST < SMALLEST_PART,
    "a file in parts has more than one"
);
/// S3 numbers parts from 1 to 10000.
const MOST_PARTS: u64 = 10_000;

/// The part size for a file of `size` bytes: 64 MiB, or larger, in whole
/// MiB, where 10000 parts of 64 MiB do not hold it.
pub fn part_size(size: u64) -> u64 {
    let needed = size.div_ceil(MOST_PARTS).div_ceil(MIB) * MIB;
    needed.max(SMALLEST_PART)
}

/// A part of a file: its number, from 1, and its bytes, `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Part {
    pub number: u32,
    pub start: u64,
    pub end: u64,
}

/// The parts of a file of `size` bytes, `part_size` each but the last.
pub fn parts(size: u64, part_size: u64) -> Vec<Part> {
    (0..size.div_ceil(part_size))
        .map(|i| Part {
            number: u32::try_from(i + 1).unwrap_or(u32::MAX),
            start: i * part_size,
            end: ((i + 1) * part_size).min(size),
        })
        .collect()
}

/// An upload begun: where it goes, S3's id for it, which file it is
/// (size and modification time, as the browser tells them) and the
/// ETags of the parts already there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Unfinished {
    pub key: String,
    pub upload_id: String,
    pub size: u64,
    pub modified: u64,
    pub part_size: u64,
    pub etags: Vec<Option<String>>,
}

impl Unfinished {
    /// The upload `upload_id` of a file of `size` bytes, modified at
    /// `modified`, to `key`, no part there yet.
    pub fn new(key: &str, upload_id: &str, size: u64, modified: u64) -> Unfinished {
        let part_size = part_size(size);
        Unfinished {
            key: key.to_owned(),
            upload_id: upload_id.to_owned(),
            size,
            modified,
            part_size,
            etags: vec![None; parts(size, part_size).len()],
        }
    }

    /// Whether a file of `size` bytes modified at `modified` is the one
    /// this upload began with.
    pub fn same_file(&self, size: u64, modified: u64) -> bool {
        self.size == size && self.modified == modified
    }

    /// The parts still to send.
    pub fn missing(&self) -> Vec<Part> {
        parts(self.size, self.part_size)
            .into_iter()
            .zip(&self.etags)
            .filter(|(_, etag)| etag.is_none())
            .map(|(part, _)| part)
            .collect()
    }

    /// The bytes already there.
    pub fn uploaded(&self) -> u64 {
        parts(self.size, self.part_size)
            .into_iter()
            .zip(&self.etags)
            .filter(|(_, etag)| etag.is_some())
            .map(|(part, _)| part.end - part.start)
            .sum()
    }

    /// Part `number` is there, with `etag`.
    pub fn sent(&mut self, number: u32, etag: &str) {
        let slot = usize::try_from(number)
            .ok()
            .and_then(|n| self.etags.get_mut(n.checked_sub(1)?));
        if let Some(slot) = slot {
            *slot = Some(etag.to_owned());
        }
    }

    /// The body of CompleteMultipartUpload, once every part is there.
    pub fn complete_xml(&self) -> Option<String> {
        let parts: Option<String> = self
            .etags
            .iter()
            .enumerate()
            .map(|(i, etag)| {
                let etag = etag.as_ref()?;
                Some(format!(
                    "<Part><PartNumber>{}</PartNumber><ETag>{}</ETag></Part>",
                    i + 1,
                    s3::escape(etag)
                ))
            })
            .collect();
        Some(format!(
            "<CompleteMultipartUpload>{}</CompleteMultipartUpload>",
            parts?
        ))
    }

    /// As text to keep: `name=value` lines, then `<part> <etag>` for each
    /// part that is there.
    pub fn to_text(&self) -> String {
        let mut text = format!(
            "key={}\nupload={}\nsize={}\nmodified={}\npart={}\n",
            self.key, self.upload_id, self.size, self.modified, self.part_size
        );
        for (i, etag) in self.etags.iter().enumerate() {
            if let Some(etag) = etag {
                text.push_str(&format!("{} {etag}\n", i + 1));
            }
        }
        text
    }

    /// What [`Unfinished::to_text`] made.
    pub fn parse(text: &str) -> Option<Unfinished> {
        let mut lines = text.lines();
        let mut field = |name: &str| {
            lines
                .next()?
                .strip_prefix(name)?
                .strip_prefix('=')
                .map(str::to_owned)
        };
        let key = field("key")?;
        let upload_id = field("upload")?;
        let size = field("size")?.parse().ok()?;
        let modified = field("modified")?.parse().ok()?;
        let part_size: u64 = field("part")?.parse().ok()?;
        if part_size == 0 {
            return None;
        }
        let mut unfinished = Unfinished {
            key,
            upload_id,
            size,
            modified,
            part_size,
            etags: vec![None; parts(size, part_size).len()],
        };
        for line in lines {
            let (number, etag) = line.split_once(' ')?;
            unfinished.sent(number.parse().ok()?, etag);
        }
        Some(unfinished)
    }
}

/// The id in S3's answer to CreateMultipartUpload.
pub fn upload_id(xml: &str) -> Option<String> {
    s3::values(xml, "UploadId").into_iter().next()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GIB: u64 = 1024 * MIB;

    #[test]
    fn parts_are_64_mib_until_10000_do_not_hold_the_file() {
        let cases = [
            (1, SMALLEST_PART),
            (16 * GIB, SMALLEST_PART),
            (625 * GIB, SMALLEST_PART),
            (626 * GIB, 65 * MIB),
            (5 * 1024 * GIB, 525 * MIB),
        ];
        for (size, want) in cases {
            assert_eq!(part_size(size), want, "{size}");
            assert!(
                parts(size, want).len() as u64 <= MOST_PARTS,
                "{size}: count"
            );
        }
    }

    #[test]
    fn parts_cover_the_file_once() {
        let p = |number, start, end| Part { number, start, end };
        let cases = [
            (10, 4, vec![p(1, 0, 4), p(2, 4, 8), p(3, 8, 10)]),
            (8, 4, vec![p(1, 0, 4), p(2, 4, 8)]),
            (3, 4, vec![p(1, 0, 3)]),
            (0, 4, vec![]),
        ];
        for (size, part_size, want) in cases {
            assert_eq!(parts(size, part_size), want, "{size} by {part_size}");
        }
    }

    #[test]
    fn unfinished_uploads_know_what_is_missing() {
        let mut up = Unfinished::new("big.iso", "id-1", 16 * GIB + 1, 1_765_000_000_000);
        assert_eq!(
            (up.etags.len(), up.missing().len(), up.uploaded()),
            (257, 257, 0)
        );
        up.sent(1, "\"aa\"");
        up.sent(257, "\"zz\"");
        up.sent(258, "\"nowhere\"");
        up.sent(0, "\"nowhere\"");
        let missing: Vec<u32> = up.missing().iter().map(|p| p.number).collect();
        assert_eq!(missing.first(), Some(&2));
        assert_eq!(missing.last(), Some(&256));
        assert_eq!(up.uploaded(), SMALLEST_PART + 1);
        assert_eq!(up.complete_xml(), None, "parts missing");
        let cases = [
            (16 * GIB + 1, 1_765_000_000_000, true),
            (16 * GIB + 1, 1_765_000_000_001, false),
            (16 * GIB, 1_765_000_000_000, false),
        ];
        for (size, modified, want) in cases {
            assert_eq!(up.same_file(size, modified), want, "{size} {modified}");
        }
    }

    #[test]
    fn unfinished_uploads_survive_as_text() {
        let mut up = Unfinished::new("Musik/a b.flac", "2f-3e", 200 * MIB, 42);
        up.sent(2, "\"b2\"");
        let text = up.to_text();
        assert_eq!(
            text,
            "key=Musik/a b.flac\nupload=2f-3e\nsize=209715200\nmodified=42\npart=67108864\n2 \"b2\"\n"
        );
        assert_eq!(Unfinished::parse(&text), Some(up));
        let broken = [
            "",
            "key=a\n",
            "key=a\nupload=b\nsize=x\nmodified=1\npart=1\n",
            "key=a\nupload=b\nsize=1\nmodified=1\npart=0\n",
        ];
        for text in broken {
            assert_eq!(Unfinished::parse(text), None, "{text:?}");
        }
    }

    #[test]
    fn completion_lists_every_part_in_order() {
        let mut up = Unfinished::new("k", "id", 100 * MIB, 1);
        up.sent(2, "\"b<\"");
        up.sent(1, "\"a\"");
        assert_eq!(
            up.complete_xml().as_deref(),
            Some(
                "<CompleteMultipartUpload>\
                 <Part><PartNumber>1</PartNumber><ETag>\"a\"</ETag></Part>\
                 <Part><PartNumber>2</PartNumber><ETag>\"b&lt;\"</ETag></Part>\
                 </CompleteMultipartUpload>"
            )
        );
    }

    #[test]
    fn upload_ids_come_from_s3s_answer() {
        let xml = "<InitiateMultipartUploadResult><Bucket>shared</Bucket><Key>big.iso</Key>\
                   <UploadId>abc-123</UploadId></InitiateMultipartUploadResult>";
        assert_eq!(upload_id(xml).as_deref(), Some("abc-123"));
        assert_eq!(upload_id("<Error/>"), None);
    }
}
