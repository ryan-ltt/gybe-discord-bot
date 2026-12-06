//! Plain HTTPS GETs for everything twilight-http doesn't cover: the setlist
//! site, Supabase, and Discord's message search.

use crate::util::Result;
use http_body_util::{BodyExt, Empty};
use hyper::{HeaderMap, Request, StatusCode, body::Bytes};
use hyper_rustls::HttpsConnector;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde::de::DeserializeOwned;
use std::{sync::LazyLock, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(30);

static CLIENT: LazyLock<Client<HttpsConnector<HttpConnector>, Empty<Bytes>>> = LazyLock::new(|| {
    let https = hyper_rustls::HttpsConnectorBuilder::new()
        .with_platform_verifier()
        .https_only()
        .enable_all_versions()
        .build();
    Client::builder(TokioExecutor::new()).build(https)
});

pub struct Response {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Bytes,
}

impl Response {
    pub fn json<T: DeserializeOwned>(&self) -> Result<T> {
        Ok(serde_json::from_slice(&self.body)?)
    }
}

pub async fn get(url: &str, headers: &[(&str, &str)]) -> Result<Response> {
    let mut req = Request::get(url).header("user-agent", "gybe-discord-bot");
    for (name, value) in headers {
        req = req.header(*name, *value);
    }
    let req = req.body(Empty::new())?;
    let res = tokio::time::timeout(TIMEOUT, async {
        let res = CLIENT.request(req).await?;
        let (parts, body) = res.into_parts();
        let body = body.collect().await?.to_bytes();
        Result::Ok(Response { status: parts.status, headers: parts.headers, body })
    })
    .await
    .map_err(|_| format!("timed out fetching {url}"))??;
    Ok(res)
}

/// GET that fails on a non-2xx status, like `if (!res.ok) throw`.
pub async fn get_json<T: DeserializeOwned>(url: &str, headers: &[(&str, &str)], what: &str) -> Result<T> {
    let res = get(url, headers).await?;
    if !res.status.is_success() {
        return Err(format!("Failed to fetch {what}: {}", res.status.as_u16()).into());
    }
    res.json()
}

/// application/x-www-form-urlencoded query string, as URLSearchParams builds it.
pub fn query(params: &[(&str, &str)]) -> String {
    let mut out = String::new();
    for (i, (key, value)) in params.iter().enumerate() {
        if i > 0 {
            out.push('&');
        }
        encode_into(&mut out, key);
        out.push('=');
        encode_into(&mut out, value);
    }
    out
}

fn encode_into(out: &mut String, s: &str) {
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'*' | b'-' | b'.' | b'_' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn encodes_like_url_search_params() {
        assert_eq!(
            super::query(&[("or", "(attended.eq.true,listened.eq.true)"), ("show_date", "like.1997-10-05*")]),
            "or=%28attended.eq.true%2Clistened.eq.true%29&show_date=like.1997-10-05*"
        );
    }
}
