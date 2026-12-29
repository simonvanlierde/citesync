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
    let mut response =
        response.map_err(|error| format!("cannot reach the CiteSync API: {error}"))?;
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
    let code = exit_code(&report).ok_or(invalid)?;
    Ok((report, code))
}

/// 1 for any finding, warnings included, as `lint` exits. `None` when it isn't a lint report.
fn exit_code(report: &Value) -> Option<u8> {
    report["summary"]["errors"].as_u64()?;
    Some(u8::from(!report["findings"].as_array()?.is_empty()))
}

pub(super) fn public_url(url: &str) -> Result<String, String> {
    let invalid =
        "give a public HTTPS URL on port 443 with no credentials and at most 2048 ASCII characters";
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

#[cfg(test)]
mod tests {
    use super::{exit_code, public_url, quote};
    use serde_json::json;

    #[test]
    fn any_finding_exits_1_as_lint_does() {
        for (errors, findings, expected) in [
            (json!(0), json!([]), Some(0)),
            (json!(0), json!([{"severity": "warning"}]), Some(1)),
            (json!(1), json!([{"severity": "error"}]), Some(1)),
            (json!(0), json!(null), None),
            (json!(null), json!([]), None),
        ] {
            let report = json!({"summary": {"errors": errors}, "findings": findings});
            assert_eq!(exit_code(&report), expected, "{report}");
        }
    }

    #[test]
    fn quote_escapes_everything_but_unreserved_bytes() {
        for (text, expected) in [
            ("", ""),
            ("azAZ09-._~", "azAZ09-._~"),
            (
                "https://example.org/a?b=c&d#e",
                "https%3A%2F%2Fexample.org%2Fa%3Fb%3Dc%26d%23e",
            ),
            ("a b+c%20", "a%20b%2Bc%2520"),
            ("\u{e9}\n", "%C3%A9%0A"),
        ] {
            assert_eq!(quote(text), expected, "{text:?}");
        }
    }

    #[test]
    fn public_url_takes_only_public_https_hosts() {
        let sized = |length: usize| format!("{:a<length$}", "https://example.org/");
        for url in [
            "https://example.org",
            "https://example.org/codemeta.json?view=jsonld#top",
            "https://example.org?view=jsonld",
            "https://example.org:443/codemeta.json",
            "https://EXAMPLE.org./codemeta.json",
            "https://xn--bcher-kva.example/@ada:1",
            "https://localhost.example.org/",
            &sized(2048),
        ] {
            assert_eq!(public_url(url).as_deref(), Ok(url));
        }
        for url in [
            "",
            "https://",
            "http://example.org/",
            "HTTPS://example.org/",
            "ftp://example.org/",
            "example.org",
            "https://ada@example.org/",
            "https://ada:secret@example.org/",
            "https://example.org:8443/",
            "https://example.org\\@internal.example/",
            "https://example.org/a b",
            "https://example.org/a\\b",
            "https://example.org/\n",
            "https://example.org/\u{e9}",
            "https://b\u{fc}cher.example/",
            "https://example..org/",
            "https://.example.org/",
            "https://example.org../",
            "https://exa_mple.org/",
            "https://intranet/",
            "https://localhost/",
            "https://citesync.localhost/",
            "https://printer.local/",
            "https://Printer.LOCAL./",
            "https://db.internal/",
            "https://nas.home.arpa/",
            "https://192.0.2.1/",
            "https://192.0.2.1./",
            "https://192.0.2.0x1/",
            "https://0xC0.0x0/",
            "https://[2001:db8::1]/",
            &sized(2049),
        ] {
            assert!(public_url(url).is_err(), "{url:?}");
        }
    }
}
