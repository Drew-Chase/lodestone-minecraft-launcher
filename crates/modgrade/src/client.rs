//! The HTTP side: one request at a time, a pause between requests, and one retry after a `Retry-After`.

use std::collections::HashMap;
use std::time::Duration;

use reqwest::StatusCode;
use tokio::sync::Mutex;
use tokio::time::Instant;

use crate::model::{Answer, Query, parse};
use crate::{batches, lookup_url};

/// The least time between two requests. Modgrade allows 60 lookups a minute from one address.
const PAUSE: Duration = Duration::from_millis(1100);
/// The longest `Retry-After` waited out. A longer one fails the lookup, and the caller tries again later.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// Why a lookup failed.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("Modgrade could not be reached: {0}")]
    Network(#[from] reqwest::Error),
    #[error("Modgrade answered {status}: {message}")]
    Status { status: u16, message: String },
    #[error("Modgrade's answer could not be read: {0}")]
    Body(#[from] serde_json::Error),
}

/// A Modgrade client. Share one: it spaces its own requests.
#[derive(Debug)]
pub struct Client {
    user_agent: String,
    last: Mutex<Option<Instant>>,
}

impl Client {
    /// A client that names itself `user_agent`, which Modgrade asks to carry the program's name and a contact.
    pub fn new(user_agent: impl Into<String>) -> Self {
        Self {
            user_agent: user_agent.into(),
            last: Mutex::new(None),
        }
    }

    /// Asks about every query, in as few requests as the batch limit allows. The answers are keyed by [`Query::key`].
    pub async fn lookup(&self, queries: &[Query]) -> Result<HashMap<String, Answer>, Error> {
        let http = lodestone_net::builder()
            .user_agent(self.user_agent.clone())
            .build()
            .unwrap_or_else(|_| lodestone_net::client());
        let mut answers = HashMap::new();
        for batch in batches(queries) {
            let body = self.request(&http, &lookup_url(&batch)).await?;
            for answer in parse(&body)? {
                answers.insert(answer.query.clone(), answer);
            }
        }
        Ok(answers)
    }

    async fn request(&self, http: &reqwest::Client, url: &str) -> Result<String, Error> {
        // The lock is held across the request, so requests from every caller go one at a time.
        let mut last = self.last.lock().await;
        let mut retried = false;
        loop {
            if let Some(previous) = *last {
                tokio::time::sleep_until(previous + PAUSE).await;
            }
            *last = Some(Instant::now());
            let response = http.get(url).send().await?;
            let status = response.status();
            if status.is_success() {
                return Ok(response.text().await?);
            }
            let wait = retry_after(response.headers());
            let message = response.text().await.unwrap_or_default();
            let busy = status == StatusCode::TOO_MANY_REQUESTS || status == StatusCode::SERVICE_UNAVAILABLE;
            match wait {
                Some(wait) if busy && !retried && wait <= LONGEST_WAIT => {
                    tracing::info!("Modgrade asked to wait {} s before the next lookup", wait.as_secs());
                    tokio::time::sleep(wait).await;
                    retried = true;
                }
                _ => {
                    return Err(Error::Status {
                        status: status.as_u16(),
                        message: error_message(&message),
                    });
                }
            }
        }
    }
}

/// The wait a `Retry-After` header asks for, in seconds. The date form is not used by Modgrade, so it is not read.
fn retry_after(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let value = headers.get(reqwest::header::RETRY_AFTER)?.to_str().ok()?;
    value.trim().parse::<u64>().ok().map(Duration::from_secs)
}

/// The `error` field of an error body, or the body itself, shortened.
pub(crate) fn error_message(body: &str) -> String {
    let message = serde_json::from_str::<serde_json::Value>(body)
        .ok()
        .and_then(|value| value.get("error").and_then(|error| error.as_str()).map(str::to_owned))
        .unwrap_or_else(|| body.trim().to_owned());
    message.chars().take(200).collect()
}

#[cfg(test)]
#[path = "../tests/client.rs"]
mod tests;
