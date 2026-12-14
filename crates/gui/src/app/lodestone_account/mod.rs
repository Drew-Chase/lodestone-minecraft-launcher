//! The Lodestone account: the launcher's sign-in to the Lodestone website, by device code.
//!
//! Sign in starts a device sign-in, shows its code, opens the website's approval page, and polls until the person approves
//! it there, denies it, or the code runs out. The poll runs as a sipper on its own task, so the UI thread never waits on the
//! network, and Cancel aborts it. The session lives in memory only: nothing here writes a token to disk.
//!
//! What each poll answer means is the pure [`next_step`], and the state each message leaves is [`LodestoneAccount::update`].

use std::time::{Duration, Instant};

use iced::Task;
use iced::task::Handle;
use lodestone_api::model::{DeviceCode, DeviceGrant, DeviceInfo, GrantedDevice, Session, User};
use lodestone_api::{Client, DevicePoll, Error, ErrorCode};
use sipper::{Sender as ProgressSender, Sipper, sipper};
use tracing::{info, warn};

use crate::app::lang;

/// How the launcher names itself to the API.
const USER_AGENT: &str = concat!("lodestone_launcher/", env!("CARGO_PKG_VERSION"));

/// The device name used when the computer's name cannot be read.
const FALLBACK_DEVICE_NAME: &str = "Lodestone";

/// The website page that lists the account's devices, where one can be removed.
const DEVICES_PATH: &str = "/dashboard/devices";

/// The public website, for when neither the code's page nor the API address names an origin.
const FALLBACK_SITE: &str = "https://lodestonelauncher.com";

/// Where the Lodestone sign-in stands.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum State {
    /// No Lodestone account is signed in.
    #[default]
    SignedOut,
    /// The sign-in is asking the API for a code.
    Starting,
    /// The code is shown, and the launcher polls until it is approved.
    Waiting {
        user_code: String,
        verification_uri: String,
        verification_uri_complete: String,
    },
    /// The sign-in was approved. The session is kept in memory only.
    SignedIn {
        user: Box<User>,
        device: GrantedDevice,
        session: Box<Session>,
    },
    /// The sign-in ended without a session.
    Failed(Failure),
}

/// Why a sign-in ended without a session. The text is looked up when it is shown, so it follows the language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// The code ran out before it was approved, or was already used.
    Expired,
    /// The sign-in was denied on the website.
    Denied,
    /// The plan's device allowance is full. `devices_page` is the website page where a device can be removed.
    DeviceLimit { devices_page: String },
    /// The API could not be reached to start the sign-in.
    Unreachable,
    /// Anything else, with the API's code or the error, for the line shown and the log.
    Other(String),
}

impl Failure {
    /// The reason as the card shows it.
    pub fn reason(&self) -> String {
        match self {
            Failure::Expired => lang::t("settings.lodestone.failed.expired").to_owned(),
            Failure::Denied => lang::t("settings.lodestone.failed.denied").to_owned(),
            Failure::DeviceLimit { .. } => lang::t("settings.lodestone.failed.device_limit").to_owned(),
            Failure::Unreachable => lang::t("settings.lodestone.failed.unreachable").to_owned(),
            Failure::Other(error) => lang::t_with("settings.lodestone.failed.other", &[("error", error.as_str())]),
        }
    }

    /// Why a start failed.
    fn of_start(error: &Error) -> Self {
        match error {
            Error::Network(_) => Failure::Unreachable,
            Error::Api { code, .. } => Failure::Other(code.to_string()),
            Error::Body(error) => Failure::Other(error.to_string()),
        }
    }
}

/// What the code shown while the poll runs carries: the code, and the pages that approve it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Prompt {
    pub user_code: String,
    pub verification_uri: String,
    pub verification_uri_complete: String,
}

impl Prompt {
    fn of(code: &DeviceCode) -> Self {
        Self {
            user_code: code.user_code.clone(),
            verification_uri: code.verification_uri.clone(),
            verification_uri_complete: code.verification_uri_complete.clone(),
        }
    }
}

/// What the Lodestone account card's controls ask for. The Settings page sends them, and the root hands them here.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// Starts a sign-in, or starts one again after a failure.
    SignIn,
    /// Puts the code shown on the clipboard.
    CopyCode,
    /// Opens the approval page again.
    OpenBrowser,
    /// Stops the sign-in under way.
    Cancel,
    /// Ends the session.
    SignOut,
    /// Opens the website page where a device can be removed, after a device limit failure.
    OpenDevicesPage,
}

/// The Lodestone account's messages: the card's actions, and what the sign-in task reports.
#[derive(Debug, Clone)]
pub enum Message {
    Action(Action),
    /// The sign-in `generation` has its code.
    Prompt {
        generation: u64,
        prompt: Prompt,
    },
    /// The sign-in `generation` ended.
    Finished {
        generation: u64,
        result: Result<Box<DeviceGrant>, Failure>,
    },
}

/// The Lodestone account's state in the root: where the sign-in stands, and the task polling for it.
#[derive(Debug, Default)]
pub struct LodestoneAccount {
    state: State,
    /// Bumped by every sign-in and cancel, so a report from an earlier sign-in is dropped.
    generation: u64,
    /// The sign-in task under way, which Cancel aborts.
    running: Option<Handle>,
}

impl LodestoneAccount {
    /// Where the sign-in stands, for the card.
    pub fn state(&self) -> &State {
        &self.state
    }

    /// Applies a message and returns the work it starts.
    pub fn update(&mut self, message: Message) -> Task<Message> {
        match message {
            Message::Action(action) => self.act(action),
            Message::Prompt { generation, prompt } => {
                if generation == self.generation && self.state == State::Starting {
                    self.state = State::Waiting {
                        user_code: prompt.user_code,
                        verification_uri: prompt.verification_uri,
                        verification_uri_complete: prompt.verification_uri_complete,
                    };
                }
                Task::none()
            }
            Message::Finished { generation, result } => {
                if generation != self.generation {
                    return Task::none();
                }
                self.running = None;
                self.state = match result {
                    Ok(grant) => {
                        let DeviceGrant { session, device } = *grant;
                        info!("Signed in to Lodestone on device {}", device.id);
                        State::SignedIn {
                            user: Box::new(session.user.clone()),
                            device,
                            session: Box::new(session),
                        }
                    }
                    Err(failure) => {
                        warn!("The Lodestone sign-in ended: {failure:?}");
                        State::Failed(failure)
                    }
                };
                Task::none()
            }
        }
    }

    fn act(&mut self, action: Action) -> Task<Message> {
        match action {
            Action::SignIn => self.sign_in(),
            Action::CopyCode => match &self.state {
                State::Waiting { user_code, .. } => iced::clipboard::write(user_code.clone()),
                _ => Task::none(),
            },
            Action::OpenBrowser => match &self.state {
                State::Waiting {
                    verification_uri_complete, ..
                } => open_page(verification_uri_complete.clone()),
                _ => Task::none(),
            },
            Action::OpenDevicesPage => match &self.state {
                State::Failed(Failure::DeviceLimit { devices_page }) => open_page(devices_page.clone()),
                _ => Task::none(),
            },
            Action::Cancel => {
                if matches!(self.state, State::Starting | State::Waiting { .. }) {
                    info!("Lodestone sign-in cancelled");
                    self.stop();
                    self.state = State::SignedOut;
                }
                Task::none()
            }
            Action::SignOut => self.sign_out(),
        }
    }

    /// Starts a sign-in, unless one is under way or an account is signed in.
    fn sign_in(&mut self) -> Task<Message> {
        if !matches!(self.state, State::SignedOut | State::Failed(_)) {
            return Task::none();
        }
        self.stop();
        self.state = State::Starting;
        let generation = self.generation;
        let (task, handle) = Task::sip(
            device_sign_in(),
            move |prompt| Message::Prompt { generation, prompt },
            move |result| Message::Finished { generation, result },
        )
        .abortable();
        self.running = Some(handle);
        task
    }

    /// Forgets the session at once, and ends it on the server in the background. A failed logout is only logged: the
    /// session's tokens are gone from the launcher either way.
    fn sign_out(&mut self) -> Task<Message> {
        if !matches!(self.state, State::SignedIn { .. }) {
            return Task::none();
        }
        let State::SignedIn { session, .. } = std::mem::take(&mut self.state) else {
            return Task::none();
        };
        info!("Signing out of Lodestone");
        let refresh_token = session.refresh_token;
        Task::future(async move {
            let client = Client::new(lodestone_api::default_base_url(), USER_AGENT);
            if let Err(error) = client.logout(&refresh_token).await {
                warn!("The Lodestone logout failed: {error}");
            }
        })
        .discard()
    }

    /// Aborts the sign-in under way, and moves to a new generation so nothing it already sent applies.
    fn stop(&mut self) {
        if let Some(handle) = self.running.take() {
            handle.abort();
        }
        self.generation = self.generation.wrapping_add(1);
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
fn open_page(url: String) -> Task<Message> {
    Task::future(open_in_browser(url)).discard()
}

async fn open_in_browser(url: String) {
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
fn device_sign_in() -> impl Sipper<Result<Box<DeviceGrant>, Failure>, Prompt> {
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

#[cfg(test)]
#[path = "../../tests/app/lodestone_account.rs"]
mod tests;
