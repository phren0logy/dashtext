use dashtext_core::Submission;
use dashtext_core::Timestamp;
use serde::Deserialize;
use url::Url;

#[derive(Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Fields {
    content: String,
    source: Option<String>,
    source_url: Option<String>,
    created_at: Option<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    flagged: bool,
}

type Result<T> = std::result::Result<T, &'static str>;

fn form(body: &[u8]) -> Result<Fields> {
    // The URL form decoder substitutes U+FFFD on invalid UTF-8. A capture must
    // not silently lose bytes, so verify escapes before handing it the body.
    let mut decoded = Vec::with_capacity(body.len());
    let mut bytes = body.iter().copied();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let mut hex = || {
                bytes
                    .next()
                    .and_then(|b| char::from(b).to_digit(16))
                    .ok_or("Invalid percent escape")
            };
            decoded.push(u8::try_from(hex()? * 16 + hex()?).map_err(|_err| "Invalid escape")?);
        } else {
            decoded.push(byte);
        }
    }
    std::str::from_utf8(&decoded).map_err(|_err| "Expected UTF-8 form values")?;
    let mut fields = Fields::default();
    let mut seen = std::collections::HashSet::new();
    for (name, value) in url::form_urlencoded::parse(body) {
        if name != "tags" && !seen.insert(name.clone()) {
            return Err("Duplicate form field");
        }
        let value = value.into_owned();
        match name.as_ref() {
            "content" => fields.content = value,
            "source" => fields.source = Some(value),
            "source_url" => fields.source_url = Some(value),
            "created_at" => fields.created_at = Some(value),
            "tags" => fields.tags.push(value),
            "flagged" => fields.flagged = value.parse().map_err(|_err| "Expected true or false")?,
            _ => return Err("Unknown form field"),
        }
    }
    Ok(fields)
}

pub(super) fn parse(kind: &str, body: &[u8]) -> Result<Submission> {
    let text = std::str::from_utf8(body).map_err(|_err| "Expected UTF-8")?;
    let fields = match kind {
        "text/plain" => Fields {
            content: text.to_owned(),
            ..Fields::default()
        },
        "application/json" => serde_json::from_slice(body)
            .map_err(|_err| "Expected JSON with a content string and supported fields")?,
        "application/x-www-form-urlencoded" => form(body)?,
        _ => return Err("Unsupported content type"),
    };
    if fields.content.trim().is_empty() || fields.content.contains('\0') {
        return Err("Expected nonempty text without NUL");
    }
    let source = fields
        .source
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty());
    if source
        .as_ref()
        .is_some_and(|s| s.len() > 128 || s.chars().any(char::is_control))
    {
        return Err("Expected a short source label");
    }
    let source_url = fields.source_url.filter(|s| !s.trim().is_empty());
    if let Some(link) = &source_url
        && (link.len() > 4096
            || link.chars().any(char::is_control)
            || !Url::parse(link).is_ok_and(|url| {
                matches!(url.scheme(), "https" | "http")
                    && url.has_host()
                    && url.username().is_empty()
                    && url.password().is_none()
            }))
    {
        return Err("Expected an HTTP or HTTPS source URL");
    }
    let created_at = fields
        .created_at
        .filter(|t| !t.is_empty())
        .map(|stamp| {
            chrono::DateTime::parse_from_rfc3339(&stamp)
                .map(|t| Timestamp::from_millis(t.timestamp_millis()))
                .map_err(|_err| "Expected an RFC 3339 timestamp")
        })
        .transpose()?;
    let tags = fields.tags.join(",");
    if tags.len() > 4096 || tags.split(',').count() > 64 || tags.chars().any(char::is_control) {
        return Err("Expected at most 64 short tags");
    }
    Ok(Submission {
        content: fields.content,
        source,
        source_url,
        created_at,
        tags,
        flagged: fields.flagged,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn accepts_plain_json_and_form_without_trimming_draft() {
        let plain = parse("text/plain", " β \n".as_bytes()).expect("plain");
        assert_eq!(plain.content, " β \n");
        assert!(plain.source.is_none());
        let form = parse(
            "application/x-www-form-urlencoded",
            b"content=call+Sam%0A&tags=work%2Fcalls&tags=phone&flagged=true",
        )
        .expect("form");
        assert_eq!(form.content, "call Sam\n");
        assert!(form.flagged);
        assert_eq!(form.tags, "work/calls,phone");
        let json=parse("application/json",br#"{"content":"hi","source":"Reader","created_at":"2026-01-01T00:00:00Z","source_url":"https://example.org"}"#).expect("json");
        assert_eq!(json.source.as_deref(), Some("Reader"));
        assert!(json.created_at.is_some());
    }
    #[test]
    fn invalid_input_never_becomes_a_draft() {
        for json in [
            "{}",
            r#"{"content":"  "}"#,
            r#"{"content":"ok","source_url":"file:///bad"}"#,
            r#"{"content":"ok","created_at":"yesterday"}"#,
            r#"{"content":"ok","folder":"trash"}"#,
        ] {
            assert!(parse("application/json", json.as_bytes()).is_err());
        }
        assert!(parse("text/plain", &[255]).is_err());
        assert!(form(b"content=%FF").is_err());
        assert!(form(b"content=bad%2").is_err());
        assert!(
            parse(
                "application/x-www-form-urlencoded",
                b"content=abc&content=other"
            )
            .is_err()
        );
    }
}
