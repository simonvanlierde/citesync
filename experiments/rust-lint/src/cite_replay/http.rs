use super::{LIMIT, endpoint_provider};
use std::io::{self, Read};
use std::time::Duration;

pub(super) fn agent(timeout: Duration) -> ureq::Agent {
    ureq::Agent::new_with_config(
        ureq::Agent::config_builder()
            .max_redirects(0)
            .http_status_as_error(false)
            .timeout_global(Some(timeout))
            .user_agent("citesync (https://github.com/simonvanlierde/citesync)")
            .build(),
    )
}

pub(super) fn fetch(agent: &ureq::Agent, url: &str) -> Result<Option<Vec<u8>>, String> {
    let provider = endpoint_provider(url).ok_or("unsupported citation metadata endpoint")?;
    get(agent, url, provider)
}

fn get(agent: &ureq::Agent, url: &str, provider: &str) -> Result<Option<Vec<u8>>, String> {
    let unavailable = |timeout| {
        if timeout {
            format!("{provider} timed out")
        } else {
            format!("{provider} unavailable")
        }
    };
    let response = agent
        .get(url)
        .call()
        .map_err(|error| unavailable(matches!(error, ureq::Error::Timeout(_))))?;
    match response.status().as_u16() {
        404 => return Ok(None),
        status @ (301 | 308) => {
            return Err(format!(
                "{provider} reports the resource moved (HTTP {status}); cite its current URL"
            ));
        }
        200 => {}
        status => return Err(format!("{provider} unavailable (HTTP {status})")),
    }
    let mut body = Vec::new();
    response
        .into_body()
        .into_reader()
        .take(LIMIT as u64 + 1)
        .read_to_end(&mut body)
        .map_err(|error| {
            unavailable(
                error.kind() == io::ErrorKind::TimedOut
                    || error
                        .get_ref()
                        .and_then(|error| error.downcast_ref::<ureq::Error>())
                        .is_some_and(|error| matches!(error, ureq::Error::Timeout(_))),
            )
        })?;
    if body.len() > LIMIT {
        return Err("citation metadata response exceeds 4 MB".into());
    }
    Ok(Some(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{BufRead, BufReader, Write};
    use std::net::TcpListener;
    use std::thread;

    #[test]
    fn refuses_unsupported_endpoints_before_any_http() {
        let client = agent(Duration::from_secs(2));
        for url in [
            "http://api.crossref.org/works/10.1234/Example",
            "https://api.crossref.org@example.org/works/10.1234/Example",
            "https://api.crossref.org.example.org/works/10.1234/Example",
            "https://api.crossref.org:443/works/10.1234/Example",
            "https://api.crossref.org/works/10.1234/Example#fragment",
        ] {
            assert_eq!(
                fetch(&client, url).err().as_deref(),
                Some("unsupported citation metadata endpoint")
            );
        }
    }

    #[test]
    fn status_limits_no_follow_and_timeout_match_python() -> io::Result<()> {
        for (status, headers, body, expected) in [
            (200, "", vec![b'a'; LIMIT], Ok(Some(vec![b'a'; LIMIT]))),
            (
                200,
                "",
                vec![b'a'; LIMIT + 1],
                Err("citation metadata response exceeds 4 MB"),
            ),
            (404, "", b"not captured".to_vec(), Ok(None)),
            (
                429,
                "",
                b"not shown".to_vec(),
                Err("crossref unavailable (HTTP 429)"),
            ),
            (
                302,
                "Location: /target\r\n",
                Vec::new(),
                Err("crossref unavailable (HTTP 302)"),
            ),
            (
                308,
                "Location: /target\r\n",
                Vec::new(),
                Err("crossref reports the resource moved (HTTP 308); cite its current URL"),
            ),
            (0, "", Vec::new(), Err("crossref timed out")),
        ] {
            let listener = TcpListener::bind("127.0.0.1:0")?;
            let url = format!("http://{}/work", listener.local_addr()?);
            let worker = thread::spawn(move || {
                let (mut stream, _) = listener.accept()?;
                let mut headers_in = BufReader::new(&stream);
                let mut line = String::new();
                headers_in.read_line(&mut line)?;
                assert_eq!(line, "GET /work HTTP/1.1\r\n");
                let mut agent_seen = false;
                loop {
                    line.clear();
                    if headers_in.read_line(&mut line)? == 0 || line == "\r\n" {
                        break;
                    }
                    let lower = line.to_ascii_lowercase();
                    assert!(!lower.starts_with("authorization:"));
                    agent_seen |= lower.starts_with("user-agent: citesync ");
                }
                assert!(agent_seen);
                if status == 0 {
                    thread::sleep(Duration::from_millis(150));
                    return Ok(());
                }
                write!(
                    stream,
                    "HTTP/1.1 {status} mock\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
                    body.len()
                )?;
                match stream.write_all(&body) {
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::BrokenPipe | io::ErrorKind::ConnectionReset
                        ) =>
                    {
                        Ok(())
                    }
                    result => result,
                }
            });
            let duration = if status == 0 {
                Duration::from_millis(60)
            } else {
                Duration::from_secs(3)
            };
            assert_eq!(
                get(&agent(duration), &url, "crossref"),
                expected.map_err(str::to_owned),
                "status {status}"
            );
            worker
                .join()
                .map_err(|_| io::Error::other("mock provider thread failed"))??;
        }
        Ok(())
    }
}
