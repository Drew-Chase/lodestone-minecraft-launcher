//! The device sign-in: start it, show its code, open the approval page, and poll until it ends. What each poll answer means
//! is the pure [`next_step`], so the schedule is tested without the network.

use std::time::{Duration, Instant};

use lodestone_api::model::{DeviceCode, DeviceGrant, DeviceInfo};
use lodestone_api::{Client, DevicePoll, Error, ErrorCode};
use sipper::{Sender as ProgressSender, Sipper, sipper};
use tracing::{info, warn};

use super::{Failure, USER_AGENT};

/// The device name used when the computer's name cannot be read.
const FALLBACK_DEVICE_NAME: &str = "Lodestone";

/// The website page that lists the account's devices, where one can be removed.
const DEVICES_PATH: &str = "/dashboard/devices";

/// The public website, for when neither the code's page nor the API address names an origin.
const FALLBACK_SITE: &str = "https://lodestonelauncher.com";

/// What the code shown while the poll runs carries: the code, and the pages that approve it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
}

impl Prompt {
    pub(super) fn of(code: &DeviceCode) -> Self {
        Self {
            user_code: code.user_code.clone(),
            verification_uri: code.verification_uri.clone(),
            verification_uri_complete: code.verification_uri_complete.clone(),
        }
    }
}

/// What one poll answered, without the parts the decision does not read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    Granted(Box<DeviceGrant>),
    /// The API answered a failure with `code`, asking to wait `retry_after`.
    Refused {
        code: ErrorCode,
        retry_after: Option<Duration>,
    },
    /// The API could not be reached.
    Unreachable,
    /// The answer could not be read.
    Unreadable(String),
}

impl Answer {
    pub fn of(result: Result<DeviceGrant, Error>) -> Self {
        match result {
            Ok(grant) => Answer::Granted(Box::new(grant)),
            Err(error @ Error::Api { .. }) => Answer::Refused {
                retry_after: error.retry_after(),
                code: error.code().cloned().unwrap_or(ErrorCode::Unknown(String::new())),
            },
            Err(Error::Network(_)) => Answer::Unreachable,
            Err(Error::Body(error)) => Answer::Unreadable(error.to_string()),
        }
    }
}

/// What the poll does after an answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Waits the poll's delay and polls again.
    Wait,
    /// The sign-in was approved.
    Done(Box<DeviceGrant>),
    /// The sign-in ended without a session.
    Fail(Failure),
}

/// The step after `answer`, received at `now`. A `slow_down` lengthens the poll's wait; a pending or unreachable poll
/// waits the same delay again, until the code expires. `devices_page` is where a device limit failure points.
pub fn next_step(poll: &mut DevicePoll, answer: Answer, now: Instant, devices_page: &str) -> Step {
    let keep_polling = |poll: &DevicePoll| if poll.expired(now) { Step::Fail(Failure::Expired) } else { Step::Wait };
    match answer {
        Answer::Granted(grant) => Step::Done(grant),
        Answer::Unreachable => keep_polling(poll),
        Answer::Unreadable(error) => Step::Fail(Failure::Other(error)),
        Answer::Refused { code, retry_after } => match code {
            ErrorCode::AuthorizationPending => keep_polling(poll),
            ErrorCode::SlowDown => {
                poll.slow_down(retry_after);
                keep_polling(poll)
            }
            ErrorCode::AccessDenied => Step::Fail(Failure::Denied),
            ErrorCode::ExpiredToken => Step::Fail(Failure::Expired),
            ErrorCode::DeviceLimitReached => Step::Fail(Failure::DeviceLimit {
                devices_page: devices_page.to_owned(),
            }),
            other => Step::Fail(Failure::Other(other.to_string())),
        },
    }
}

/// How long to wait before the next poll at `now`: the poll's delay, cut short at the code's expiry. `None` once the code
/// has expired.
pub fn wait_before_poll(poll: &DevicePoll, now: Instant) -> Option<Duration> {
    if poll.expired(now) {
        return None;
    }
    Some(poll.delay().min(poll.expires_at() - now))
}

/// The device a sign-in starts for: the computer's name (`host`, or "Lodestone" when it has none), the OS and the
/// launcher's version, each cut to the length the API takes, with control characters dropped.
pub fn device_info(host: Option<String>) -> DeviceInfo {
    let name = host.map(|host| clean(&host, 64)).filter(|name| !name.is_empty());
    DeviceInfo {
        name: name.unwrap_or_else(|| FALLBACK_DEVICE_NAME.to_owned()),
        os: clean(std::env::consts::OS, 32),
        app_version: clean(env!("CARGO_PKG_VERSION"), 32),
    }
}

/// `text` without control characters or surrounding spaces, at most `max` characters long.
fn clean(text: &str, max: usize) -> String {
    let kept: String = text.chars().filter(|letter| !letter.is_control()).collect();
    let cut: String = kept.trim().chars().take(max).collect();
    cut.trim_end().to_owned()
}

/// The website page that lists the account's devices. The site is the origin of the code's approval page, which the API
/// builds from the website's address; otherwise the API address's origin, and otherwise the public site.
pub fn devices_page(verification_uri: &str, api_base: &str) -> String {
    let site = web_origin(verification_uri).or_else(|| web_origin(api_base)).unwrap_or(FALLBACK_SITE);
    format!("{site}{DEVICES_PATH}")
}

/// The `scheme://host[:port]` part of an `http` or `https` address, or `None` for any other address.
pub fn web_origin(address: &str) -> Option<&str> {
    let (scheme, rest) = address.split_once("://")?;
    if !scheme.eq_ignore_ascii_case("http") && !scheme.eq_ignore_ascii_case("https") {
        return None;
    }
    let host_len = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    if host_len == 0 {
        return None;
    }
    Some(&address[..scheme.len() + 3 + host_len])
}

/// Opens `url` in the browser on the blocking pool. Only `http` and `https` addresses are opened; a failure is logged.
pub(super) async fn open_in_browser(url: String) {
    if web_origin(&url).is_none() {
        warn!("Not opening {url}: not a web address");
        return;
    }
    let shown = url.clone();
    match tokio::task::spawn_blocking(move || open::that_detached(&url)).await {
        Ok(Ok(())) => info!("Opened {shown} in the default browser"),
        Ok(Err(error)) => warn!("Failed to open {shown}: {error}"),
        Err(error) => warn!("Failed to open {shown}: {error}"),
    }
}

/// The sign-in: starts it, reports the code, opens the approval page, and polls until it ends.
pub(super) fn device_sign_in() -> impl Sipper<Result<Box<DeviceGrant>, Failure>, Prompt> {
    sipper(move |mut progress: ProgressSender<Prompt>| async move {
        let client = Client::new(lodestone_api::default_base_url(), USER_AGENT);
        let host = tokio::task::spawn_blocking(sysinfo::System::host_name).await.ok().flatten();
        let code = client.device_start(&device_info(host)).await.map_err(|error| {
            warn!("The Lodestone sign-in could not start: {error}");
            Failure::of_start(&error)
        })?;
        let mut poll = DevicePoll::new(&code, Instant::now());
        let devices = devices_page(&code.verification_uri, client.base_url());
        progress.send(Prompt::of(&code)).await;
        open_in_browser(code.verification_uri_complete.clone()).await;
        loop {
            let Some(wait) = wait_before_poll(&poll, Instant::now()) else {
                return Err(Failure::Expired);
            };
            tokio::time::sleep(wait).await;
            if poll.expired(Instant::now()) {
                return Err(Failure::Expired);
            }
            let answer = Answer::of(client.device_token(&code.device_code).await);
            if answer == Answer::Unreachable {
                warn!("The Lodestone API could not be reached; polling again");
            }
            match next_step(&mut poll, answer, Instant::now(), &devices) {
                Step::Wait => {}
                Step::Done(grant) => return Ok(grant),
                Step::Fail(failure) => return Err(failure),
            }
        }
    })
}
