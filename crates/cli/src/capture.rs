use base64::{Engine as _, engine::general_purpose};
use serde::de::{MapAccess, Visitor, value::MapAccessDeserializer};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fmt;
use std::fs::{self, OpenOptions};
use std::io::{self, Read};
use std::marker::PhantomData;
use std::path::Path;
use toml::value::{Datetime, Offset};

pub(super) const MAX_CAPTURE_BYTES: usize = 54_000_000;
pub(super) const MAX_RESPONSE_BYTES: usize = 4_000_000;
const INVALID: &str = "cannot read citation capture";
const PIN: &str = include_str!("../../../src/citesync/MAPPING_SOURCE");
const MAPPING: &[u8] = include_bytes!("../../../src/citesync/mapping-local.json");

#[derive(Deserialize, Serialize)]
pub(super) struct Manifest {
    schema_version: u32,
    pub(super) mapping_sha256: String,
    responses: Vec<ResponseObject>,
}

#[derive(Deserialize)]
struct Bundle {
    #[serde(deserialize_with = "object")]
    manifest: Manifest,
    files: Map<String, Value>,
}

#[derive(Deserialize, Serialize)]
#[serde(transparent)]
struct ResponseObject(#[serde(deserialize_with = "object")] Row);

fn object<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<T, D::Error> {
    struct Object<T>(PhantomData<T>);

    impl<'de, T: Deserialize<'de>> Visitor<'de> for Object<T> {
        type Value = T;

        fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
            formatter.write_str("a JSON object")
        }

        fn visit_map<A: MapAccess<'de>>(self, map: A) -> Result<T, A::Error> {
            T::deserialize(MapAccessDeserializer::new(map))
        }
    }

    deserializer.deserialize_map(Object(PhantomData))
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Row {
    provider: String,
    url: String,
    status: u16,
    retrieved_at: String,
    sha256: String,
    file: String,
}

pub(super) struct Capture {
    pub(super) manifest: Manifest,
    bodies: HashMap<String, Vec<u8>>,
}

fn sha256(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(super) fn mapping() -> serde_json::Value {
    // The pinned tag and commit describe the mapping used to render the replay.
    // The manifest separately records the byte digest.
    PIN.lines()
        .filter_map(|line| line.split_once(' '))
        .filter(|(key, _)| matches!(*key, "tag" | "commit"))
        .map(|(key, value)| (key.to_owned(), serde_json::Value::from(value)))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

fn provider(url: &str) -> Option<&'static str> {
    if !url
        .bytes()
        .all(|byte| matches!(byte, b'!'..=b'~') && !matches!(byte, b'#' | b'\\'))
    {
        return None;
    }
    Some(
        match url.strip_prefix("https://")?.split(['/', '?']).next()? {
            "api.crossref.org" => "crossref",
            "api.datacite.org" => "datacite",
            "export.arxiv.org" => "arxiv",
            "api.github.com" | "raw.githubusercontent.com" => "github",
            "api.openalex.org" => "openalex",
            _ => return None,
        },
    )
}

pub(super) fn bounded(reader: impl Read, limit: usize, too_big: &str) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::new();
    reader
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| error.to_string())?;
    if bytes.len() > limit {
        return Err(too_big.into());
    }
    Ok(bytes)
}

fn read(path: &Path, limit: usize, too_big: &str) -> Result<Vec<u8>, String> {
    let open = || -> io::Result<_> {
        let expected = fs::symlink_metadata(path)?;
        if !expected.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt as _;
            options.custom_flags(libc::O_NONBLOCK | libc::O_NOFOLLOW);
        }
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const OPEN_REPARSE_POINT: u32 = 0x0020_0000;
            options.custom_flags(OPEN_REPARSE_POINT);
        }
        let file = options.open(path)?;
        let opened = file.metadata()?;
        if !opened.is_file() {
            return Err(io::Error::other("not a regular file"));
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            if (opened.dev(), opened.ino()) != (expected.dev(), expected.ino()) {
                return Err(io::Error::other("capture file changed while opening it"));
            }
        }
        Ok(file)
    };
    bounded(
        open().map_err(|_| "expected a regular file in the citation capture")?,
        limit,
        too_big,
    )
}

fn parse<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Result<T, String> {
    let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(bytes);
    let mut reader = serde_json::Deserializer::from_slice(bytes);
    let value = object(&mut reader).map_err(|_| INVALID)?;
    reader.end().map_err(|_| INVALID)?;
    Ok(value)
}

fn timestamp(value: &str) -> bool {
    value.parse::<Datetime>().is_ok_and(|parsed| {
        parsed.date.is_some_and(|date| {
            let days = match date.month {
                2 if date.year % 4 == 0 && (date.year % 100 != 0 || date.year % 400 == 0) => 29,
                2 => 28,
                4 | 6 | 9 | 11 => 30,
                _ => 31,
            };
            date.year > 0 && date.day <= days
        }) && parsed.time.is_some_and(|time| time.second != Some(60))
            && matches!(
                parsed.offset,
                Some(Offset::Z | Offset::Custom { minutes: 0 })
            )
            && !value.ends_with('z')
    })
}

impl Capture {
    pub(super) fn load(path: &Path) -> Result<Self, String> {
        if path.is_dir() {
            let read_response = |name: &str| {
                read(
                    &path.join(name),
                    MAX_RESPONSE_BYTES,
                    "citation response exceeds 4 MB",
                )
            };
            let manifest = parse(&read_response("responses.json")?)?;
            Self::verify(manifest, read_response)
        } else {
            let raw = read(path, MAX_CAPTURE_BYTES, "citation capture exceeds 54 MB")?;
            let mut fields: Map<String, Value> = parse(&raw)?;
            let bundle = fields.remove("capture").unwrap_or(Value::Object(fields));
            Self::from_value(bundle)
        }
    }

    fn from_value(bundle: Value) -> Result<Self, String> {
        let bundle = object(bundle).map_err(|_| INVALID)?;
        Self::from_bundle(bundle)
    }

    fn from_bundle(bundle: Bundle) -> Result<Self, String> {
        Self::verify(bundle.manifest, |name| {
            let encoded = bundle.files.get(name).ok_or(INVALID)?;
            let invalid = || format!("{name}: expected a base64 citation response up to 4 MB");
            let encoded = encoded
                .as_str()
                .filter(|text| text.len() <= 4 * MAX_RESPONSE_BYTES.div_ceil(3))
                .ok_or_else(invalid)?;
            let decoder = general_purpose::GeneralPurpose::new(
                &base64::alphabet::STANDARD,
                general_purpose::GeneralPurposeConfig::new().with_decode_allow_trailing_bits(true),
            );
            let bytes = decoder.decode(encoded).map_err(|_| INVALID)?;
            if bytes.len() > MAX_RESPONSE_BYTES {
                return Err(format!("{name}: citation response exceeds 4 MB"));
            }
            Ok(bytes)
        })
    }

    fn verify(
        manifest: Manifest,
        read_response: impl Fn(&str) -> Result<Vec<u8>, String>,
    ) -> Result<Self, String> {
        if manifest.schema_version != 1 || manifest.mapping_sha256 != sha256(MAPPING) {
            return Err("citation capture uses a different schema or mapping".into());
        }
        if manifest.responses.len() > 10 {
            return Err("citation capture has an invalid response list".into());
        }
        let mut bodies = HashMap::new();
        for (index, ResponseObject(row)) in manifest.responses.iter().enumerate() {
            let position = index + 1;
            let file = format!("response-{position}.bin");
            if row.file != file
                || provider(&row.url) != Some(row.provider.as_str())
                || bodies.contains_key(&row.url)
                || !matches!(row.status, 200 | 404)
                || !timestamp(&row.retrieved_at)
            {
                return Err(format!(
                    "citation capture has an invalid response at position {position}"
                ));
            }
            let bytes = read_response(&file)?;
            if row.sha256 != sha256(&bytes) {
                return Err(format!("citation capture checksum differs for {file}"));
            }
            bodies.insert(row.url.clone(), bytes);
        }
        Ok(Self { manifest, bodies })
    }

    pub(super) fn get(&self, url: &str) -> Result<Option<&[u8]>, String> {
        let row = self
            .manifest
            .responses
            .iter()
            .map(|row| &row.0)
            .find(|row| row.url == url);
        match row {
            Some(row) if row.status == 404 => Ok(None),
            Some(_) => self
                .bodies
                .get(url)
                .map(Vec::as_slice)
                .map(Some)
                .ok_or_else(|| INVALID.into()),
            None => Err(format!(
                "citation capture lacks a response for {}",
                provider(url).unwrap_or("the provider")
            )),
        }
    }

    pub(super) fn save_bundle(bundle: serde_json::Value, destination: &Path) -> Result<(), String> {
        let verified = Self::from_value(bundle)?;
        let mut files = verified
            .manifest
            .responses
            .iter()
            .map(|ResponseObject(row)| {
                let bytes = verified.bodies.get(&row.url).ok_or(INVALID)?;
                Ok((row.file.as_str(), bytes.as_slice()))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let manifest =
            serde_json::to_vec_pretty(&verified.manifest).map_err(|error| error.to_string())?;
        files.push(("responses.json", &manifest));
        install_capture(destination, &files)
    }
}

pub(super) fn new_directory(path: &Path) -> Result<(), String> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err("--save-responses requires a new directory".into()),
        // A missing parent also reads as not found, and so does a file parent on Windows.
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            if fs::metadata(parent).is_ok_and(|metadata| metadata.is_dir()) {
                Ok(())
            } else {
                Err(format!(
                    "--save-responses needs an existing parent directory: {}",
                    parent.display()
                ))
            }
        }
        Err(error) => Err(error.to_string()),
    }
}

fn install_capture(destination: &Path, files: &[(&str, &[u8])]) -> Result<(), String> {
    crate::fs::publish_capture(destination, files).map_err(|error| {
        if error.kind() == io::ErrorKind::AlreadyExists {
            "--save-responses requires a new directory".into()
        } else {
            format!(
                "cannot finish capture at {}: {error}",
                destination.display()
            )
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_does_not_replace_a_competing_empty_capture_directory() -> io::Result<()> {
        let root = tempfile::tempdir()?;
        let target = root.path().join("target");
        let files = [
            ("response-1.bin", &b"provider body"[..]),
            ("responses.json", &b"new manifest"[..]),
        ];
        fs::create_dir(&target)?;

        let before = same_file::Handle::from_path(&target)?;
        assert_eq!(
            install_capture(&target, &files),
            Err("--save-responses requires a new directory".into())
        );
        assert_eq!(before, same_file::Handle::from_path(&target)?);
        assert!(fs::read_dir(&target)?.next().is_none());

        let fresh = root.path().join("fresh");
        assert_eq!(install_capture(&fresh, &files), Ok(()));
        assert_eq!(fs::read(fresh.join("responses.json"))?, b"new manifest");
        assert_eq!(fs::read(fresh.join("response-1.bin"))?, b"provider body");
        assert_eq!(fs::read_dir(root.path())?.count(), 2);
        Ok(())
    }

    #[test]
    fn saved_responses_replay_and_never_reuse_a_path() -> Result<(), String> {
        let bundle: Value =
            serde_json::from_str(include_str!("../tests/fixtures/citation-capture.json"))
                .map_err(|error| error.to_string())?;
        let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
        let destination = dir.path().join("responses");
        Capture::save_bundle(bundle.clone(), &destination)?;
        let saved = Capture::load(&destination)?;
        let url = "https://api.crossref.org/works/10.12345%2FExample";
        assert!(saved.get(url)?.is_some_and(|body| !body.is_empty()));
        assert_eq!(
            Capture::save_bundle(bundle, &destination).err().as_deref(),
            Some("--save-responses requires a new directory")
        );
        fs::write(dir.path().join("plain"), b"file").map_err(|error| error.to_string())?;
        for missing_parent in ["plain/child", "absent/child"] {
            assert!(
                new_directory(&dir.path().join(missing_parent)).is_err(),
                "{missing_parent}"
            );
        }
        assert_eq!(new_directory(&dir.path().join("fresh")), Ok(()));
        Ok(())
    }
}
