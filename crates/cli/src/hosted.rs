use crate::capture::{MAX_CAPTURE_BYTES, MAX_RESPONSE_BYTES, bounded};
use serde_json::Value;
use std::fmt::Write as _;
use std::time::Duration;
use ureq::http::Response;

const BASE: &str = "https://simonvanlierde.com/citesync/api/v1";

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_global(Some(Duration::from_secs(15)))
        .user_agent(concat!("citesync/", env!("CARGO_PKG_VERSION")))
        .build()
        .into()
}

fn json(
    response: Result<Response<ureq::Body>, ureq::Error>,
    limit: usize,
    invalid: &str,
) -> Result<Value, String> {
    let mut response = response.map_err(|_| invalid)?;
    let status = response.status();
    if status.is_redirection() {
        return Err(format!(
            "the CiteSync API returned a redirect (HTTP {status})"
        ));
    }
    let bytes = bounded(
        response.body_mut().as_reader(),
        limit,
        "the CiteSync API response is too large",
    )?;
    let parsed = serde_json::from_slice::<Value>(&bytes);
    if !status.is_success() {
        if let Ok(value) = parsed
            && let Some(detail) = value["detail"].as_str().filter(|detail| !detail.is_empty())
        {
            return Err(detail.into());
        }
        return Err(format!("the CiteSync API answered HTTP {status}"));
    }
    parsed.map_err(|_| invalid.into())
}

pub(super) fn cite(payload: &Value) -> Result<Value, String> {
    let bytes = serde_json::to_vec(payload).map_err(|error| error.to_string())?;
    let request = agent()
        .post(format!("{BASE}/cite"))
        .header("content-type", "application/json")
        .send(bytes.as_slice());
    let invalid = "the CiteSync API did not return a citation report";
    let report = json(request, MAX_CAPTURE_BYTES + MAX_RESPONSE_BYTES, invalid)?;
    if report["schema_version"] != 1
        || !report["citation"]["text"].is_string()
        || !report["errors"].as_array().is_some_and(Vec::is_empty)
    {
        return Err(invalid.into());
    }
    Ok(report)
}

pub(super) fn quote(text: &str) -> String {
    let mut escaped = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

pub(super) fn lint_url(url: &str, filename: Option<&str>) -> Result<(Value, u8), String> {
    let mut endpoint = format!("{BASE}/lint?url={}", quote(url));
    if let Some(filename) = filename {
        let _ = write!(endpoint, "&filename={}", quote(filename));
    }
    let invalid = "the CiteSync API did not return a lint report";
    let report = json(agent().get(endpoint).call(), MAX_RESPONSE_BYTES, invalid)?;
    let errors = report["summary"]["errors"].as_u64().ok_or(invalid)?;
    if !report["findings"].is_array() {
        return Err(invalid.into());
    }
    Ok((report, u8::from(errors > 0)))
}

pub(super) fn public_url(url: &str) -> Result<String, String> {
    let invalid = "give a public HTTPS URL with no credentials and at most 2048 ASCII characters";
    let Some(rest) = url.strip_prefix("https://") else {
        return Err(invalid.into());
    };
    if url.len() > 2048
        || !url
            .bytes()
            .all(|byte| matches!(byte, b'!'..=b'~') && byte != b'\\')
    {
        return Err(invalid.into());
    }
    let host = rest.split(['/', '?', '#']).next().ok_or(invalid)?;
    let host = host.strip_suffix(":443").unwrap_or(host);
    let canonical = host.strip_suffix('.').unwrap_or(host).to_ascii_lowercase();
    let tld = canonical.rsplit('.').next().ok_or(invalid)?;
    let numeric_tld = tld.bytes().all(|byte| byte.is_ascii_digit())
        || tld
            .strip_prefix("0x")
            .is_some_and(|tail| tail.bytes().all(|byte| byte.is_ascii_hexdigit()));
    if !canonical.contains('.')
        || canonical.split('.').any(|label| {
            label.is_empty()
                || !label
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
        })
        || numeric_tld
        || [".localhost", ".local", ".internal", ".home.arpa"]
            .iter()
            .any(|tail| canonical.ends_with(tail))
    {
        return Err(invalid.into());
    }
    Ok(url.into())
}
