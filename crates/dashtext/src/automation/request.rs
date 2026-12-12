//! HTTP actions pass the entire request on stdin so private text and header
//! values are never exposed in process arguments or temporary files.
use std::collections::BTreeMap;
use std::collections::HashSet;
use std::process::Command;

use anyhow::Context as _;
use anyhow::ensure;
use http::HeaderName;
use http::HeaderValue;

use super::invoke;
use super::template;
use super::web_url;

pub(super) type Headers = BTreeMap<String, String>;

pub(super) fn validate(headers: &Headers) -> anyhow::Result<()> {
    let mut seen = HashSet::new();
    for (name, value) in headers {
        let key = HeaderName::from_bytes(name.as_bytes()).context("invalid header name")?;
        ensure!(
            !matches!(
                key.as_str(),
                "content-length"
                    | "transfer-encoding"
                    | "host"
                    | "connection"
                    | "proxy-authorization"
            ),
            "curl manages the {name} header"
        );
        ensure!(seen.insert(key), "duplicate header {name}");
        HeaderValue::from_str(value).context("invalid header value")?;
        template::validate(value)?;
    }
    Ok(())
}

// curl's quoted configuration format accepts only a small set of escapes.
// data-raw treats a leading @ literally, including in text copied from a draft.
fn option(config: &mut String, key: &str, value: &str) -> anyhow::Result<()> {
    ensure!(!value.contains('\0'), "HTTP requests cannot contain NUL");
    config.push_str(key);
    config.push_str(" = \"");
    for ch in value.chars() {
        match ch {
            '\\' => config.push_str("\\\\"),
            '"' => config.push_str("\\\""),
            '\r' => config.push_str("\\r"),
            '\n' => config.push_str("\\n"),
            '\t' => config.push_str("\\t"),
            _ => config.push(ch),
        }
    }
    config.push_str("\"\n");
    Ok(())
}

fn configuration(
    url: &str,
    body: Option<&str>,
    headers: &Headers,
    render: impl Fn(&str) -> anyhow::Result<String>,
) -> anyhow::Result<String> {
    let mut config = String::new();
    option(&mut config, "url", &web_url(&render(url)?)?)?;
    for (name, value) in headers {
        let value = render(value)?;
        HeaderValue::from_str(&value)
            .with_context(|| format!("invalid value for header {name}"))?;
        ensure!(!value.trim().is_empty(), "empty header {name}");
        option(&mut config, "header", &format!("{name}: {value}"))?;
    }
    if let Some(body) = body {
        if !headers
            .keys()
            .any(|key| key.eq_ignore_ascii_case("content-type"))
        {
            option(
                &mut config,
                "header",
                "Content-Type: text/plain; charset=utf-8",
            )?;
        }
        option(&mut config, "data-raw", &render(body)?)?;
    }
    Ok(config)
}

pub(super) fn send(
    url: &str,
    body: Option<&str>,
    headers: &Headers,
    render: impl Fn(&str) -> anyhow::Result<String>,
) -> anyhow::Result<String> {
    let config = configuration(url, body, headers, render)?;
    let mut cmd = Command::new("curl");
    cmd.args([
        "--disable",
        "--silent",
        "--write-out",
        "\n%{response_code}",
        "--globoff",
        "--max-time",
        "30",
        "--max-filesize",
        "8388608",
        "--proto",
        "=http,https",
        "--config",
        "-",
    ]);
    let response = invoke(&mut cmd, &config, true)?;
    let (body, status) = response.rsplit_once('\n').context("missing HTTP status")?;
    ensure!(status.starts_with('2'), "HTTP {status}");
    Ok(body.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_malformed_duplicate_and_transport_headers() {
        for name in ["Bad name", "HOST", "Content-Length", "transfer-encoding"] {
            assert!(validate(&Headers::from([(name.to_owned(), "foo".into())])).is_err());
        }
        assert!(
            validate(&Headers::from([
                ("Accept".into(), "a".into()),
                ("accept".into(), "b".into())
            ]))
            .is_err()
        );
        let headers = Headers::from([("X-Title".into(), "[[title]]".into())]);
        assert!(
            configuration("https://example.org", None, &headers, |s| Ok(
                s.replace("[[title]]", "one\r\nSecond: two")
            ))
            .is_err()
        );
    }
    #[test]
    fn escapes_config_and_respects_content_type() {
        let headers = Headers::from([("content-type".into(), "application/json".into())]);
        let config = configuration(
            "https://example.org",
            Some("@file\n\"quoted\"\\end"),
            &headers,
            |s| Ok(s.to_owned()),
        )
        .expect("config");
        assert_eq!(config.lines().count(), 3);
        assert!(!config.contains("text/plain"));
        assert!(config.contains(r#"data-raw = "@file\n\"quoted\"\\end""#));
    }
}
