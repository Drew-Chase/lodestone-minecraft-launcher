//! How worrying one access is. Each rule that fits an access gives a reason with a weight, and the access scores the
//! heaviest of them, from 0 to 100. The rules look only at what was touched and how, so they are worked out when a log is
//! shown, and a change to them applies to every run kept.
//!
//! A score is a prompt to look closer, not a verdict: a mod that syncs settings to its own site reaches an unknown host,
//! and a malicious one can hide behind a known one.

use std::path::Path;

/// How a score reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Level {
    None,
    Low,
    Medium,
    High,
    Critical,
}

impl Level {
    pub fn of(score: u8) -> Self {
        match score {
            0..10 => Level::None,
            10..30 => Level::Low,
            30..60 => Level::Medium,
            60..85 => Level::High,
            _ => Level::Critical,
        }
    }

    pub fn label_key(self) -> &'static str {
        match self {
            Level::None => "activity.level.none",
            Level::Low => "activity.level.low",
            Level::Medium => "activity.level.medium",
            Level::High => "activity.level.high",
            Level::Critical => "activity.level.critical",
        }
    }
}

/// Why an access scored what it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Reason {
    InsideInstance,
    GameNatives,
    LauncherFiles,
    HardwareQuery,
    OutsideInstance,
    IntoModsFolder,
    JarOutsideMods,
    Executable,
    DeleteOutside,
    BrowserData,
    DiscordData,
    LauncherAccounts,
    CryptoWallet,
    Credentials,
    MessengerData,
    StartupLocation,
    LocalAddress,
    KnownHost,
    UnknownHost,
    PlainHttp,
    RawAddress,
    UnusualPort,
    PasteOrTunnel,
    IpLookup,
    DiscordWebhook,
    TelegramBot,
    OpensLink,
    StartsProgram,
    StartsShell,
    NativeSystem,
    NativeInside,
    NativeOutside,
    RemoteCode,
}

impl Reason {
    pub fn weight(self) -> u8 {
        match self {
            Reason::InsideInstance => 0,
            Reason::LocalAddress | Reason::KnownHost | Reason::GameNatives => 3,
            Reason::HardwareQuery => 15,
            Reason::LauncherFiles => 12,
            Reason::UnknownHost | Reason::OpensLink | Reason::NativeInside => 20,
            Reason::NativeSystem => 25,
            Reason::OutsideInstance => 32,
            Reason::UnusualPort => 35,
            Reason::PlainHttp => 40,
            Reason::RawAddress => 45,
            Reason::DeleteOutside => 55,
            Reason::IpLookup | Reason::NativeOutside => 65,
            Reason::IntoModsFolder | Reason::JarOutsideMods | Reason::StartsProgram => 70,
            Reason::PasteOrTunnel | Reason::Executable => 75,
            Reason::StartsShell | Reason::TelegramBot | Reason::StartupLocation => 90,
            Reason::BrowserData
            | Reason::DiscordData
            | Reason::LauncherAccounts
            | Reason::CryptoWallet
            | Reason::Credentials
            | Reason::MessengerData
            | Reason::DiscordWebhook
            | Reason::RemoteCode => 95,
        }
    }

    /// The lang key of the line that explains this reason.
    pub fn key(self) -> &'static str {
        match self {
            Reason::InsideInstance => "activity.reason.inside_instance",
            Reason::GameNatives => "activity.reason.game_natives",
            Reason::HardwareQuery => "activity.reason.hardware_query",
            Reason::LauncherFiles => "activity.reason.launcher_files",
            Reason::OutsideInstance => "activity.reason.outside_instance",
            Reason::IntoModsFolder => "activity.reason.into_mods_folder",
            Reason::JarOutsideMods => "activity.reason.jar_outside_mods",
            Reason::Executable => "activity.reason.executable",
            Reason::DeleteOutside => "activity.reason.delete_outside",
            Reason::BrowserData => "activity.reason.browser_data",
            Reason::DiscordData => "activity.reason.discord_data",
            Reason::LauncherAccounts => "activity.reason.launcher_accounts",
            Reason::CryptoWallet => "activity.reason.crypto_wallet",
            Reason::Credentials => "activity.reason.credentials",
            Reason::MessengerData => "activity.reason.messenger_data",
            Reason::StartupLocation => "activity.reason.startup_location",
            Reason::LocalAddress => "activity.reason.local_address",
            Reason::KnownHost => "activity.reason.known_host",
            Reason::UnknownHost => "activity.reason.unknown_host",
            Reason::PlainHttp => "activity.reason.plain_http",
            Reason::RawAddress => "activity.reason.raw_address",
            Reason::UnusualPort => "activity.reason.unusual_port",
            Reason::PasteOrTunnel => "activity.reason.paste_or_tunnel",
            Reason::IpLookup => "activity.reason.ip_lookup",
            Reason::DiscordWebhook => "activity.reason.discord_webhook",
            Reason::TelegramBot => "activity.reason.telegram_bot",
            Reason::OpensLink => "activity.reason.opens_link",
            Reason::StartsProgram => "activity.reason.starts_program",
            Reason::StartsShell => "activity.reason.starts_shell",
            Reason::NativeSystem => "activity.reason.native_system",
            Reason::NativeInside => "activity.reason.native_inside",
            Reason::NativeOutside => "activity.reason.native_outside",
            Reason::RemoteCode => "activity.reason.remote_code",
        }
    }
}

/// An access's score and the reasons behind it, heaviest first.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Assessment {
    pub score: u8,
    pub reasons: Vec<Reason>,
}

impl Assessment {
    pub fn level(&self) -> Level {
        Level::of(self.score)
    }

    fn from(mut reasons: Vec<Reason>) -> Self {
        reasons.sort_by_key(|reason| std::cmp::Reverse(reason.weight()));
        reasons.dedup();
        let score = reasons.first().map_or(0, |reason| reason.weight());
        Self { score, reasons }
    }
}

/// The folders an access is judged against.
#[derive(Debug, Clone)]
pub struct Context {
    /// The instance folder, which is the game's own.
    pub instance: String,
    /// The launcher's data folder, which holds the shared libraries, runtimes and assets.
    pub data_root: String,
}

impl Context {
    pub fn new(instance: &Path, data_root: &Path) -> Self {
        Self {
            instance: folder(&instance.display().to_string()),
            data_root: folder(&data_root.display().to_string()),
        }
    }
}

/// A path in the one form the rules compare: forward slashes and lower case.
fn normal(path: &str) -> String {
    path.replace('\\', "/").to_lowercase()
}

/// `path` in [`normal`] form, ending in a slash so that a sibling folder with a longer name never matches it.
fn folder(path: &str) -> String {
    let path = normal(path);
    if path.ends_with('/') { path } else { format!("{path}/") }
}

/// Scores one access: its kind (`file`, `network`, `process`, `native` or `code`), its operation and what it touched.
pub fn assess(kind: &str, operation: &str, target: &str, context: &Context) -> Assessment {
    match kind {
        "file" => Assessment::from(file(operation, target, context)),
        "network" => Assessment::from(network(operation, target)),
        "process" => Assessment::from(process(target)),
        "native" => Assessment::from(vec![native(target, context)]),
        "code" => Assessment::from(vec![Reason::RemoteCode]),
        _ => Assessment::from(Vec::new()),
    }
}

const EXECUTABLES: &[&str] = &[
    ".exe", ".dll", ".scr", ".msi", ".bat", ".cmd", ".ps1", ".vbs", ".vbe", ".wsf", ".hta", ".lnk", ".sh", ".command", ".so", ".dylib", ".plist",
    ".desktop", ".service",
];

fn file(operation: &str, target: &str, context: &Context) -> Vec<Reason> {
    let path = normal(target);
    // LWJGL unpacks the game's native libraries into the launcher's natives folder on whatever thread first needs them, which
    // can be a mod's. Those files are the game's own.
    if path.starts_with(&format!("{}meta/natives/", context.data_root)) {
        return vec![Reason::GameNatives];
    }
    // Reading what the system says of itself (devices under /sys, the CPU and memory under /proc) is how renderers and
    // performance mods pick their settings. Writing there is not.
    if matches!(operation, "read" | "list") && (path.starts_with("/sys/") || path.starts_with("/proc/")) {
        return vec![Reason::HardwareQuery];
    }
    let writes = matches!(operation, "write" | "move" | "delete");
    let mut reasons = sensitive(&path);
    if path.starts_with(&context.instance) || format!("{path}/") == context.instance {
        let inside = &path[context.instance.len().min(path.len())..];
        if writes && (inside.starts_with("mods/") || inside == "mods") {
            reasons.push(Reason::IntoModsFolder);
        } else if writes && EXECUTABLES.iter().any(|extension| path.ends_with(extension)) {
            reasons.push(Reason::Executable);
        } else {
            reasons.push(Reason::InsideInstance);
        }
        return reasons;
    }
    if writes && EXECUTABLES.iter().any(|extension| path.ends_with(extension)) {
        reasons.push(Reason::Executable);
    }
    if writes && path.ends_with(".jar") {
        reasons.push(Reason::JarOutsideMods);
    }
    if operation == "delete" {
        reasons.push(Reason::DeleteOutside);
    }
    if path.starts_with(&context.data_root) {
        reasons.push(Reason::LauncherFiles);
    } else {
        reasons.push(Reason::OutsideInstance);
    }
    reasons
}

/// The rules for the places stealers look: browsers, chat apps, launchers, wallets, keys and the places a program goes
/// to start with the computer. `path` is in [`normal`] form.
fn sensitive(path: &str) -> Vec<Reason> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let mut reasons = Vec::new();
    const BROWSERS: &[&str] = &[
        "google/chrome",
        "google-chrome",
        "chromium",
        "bravesoftware",
        "microsoft/edge",
        "microsoft-edge",
        "opera software",
        "/opera/",
        "vivaldi",
        "yandexbrowser",
        "mozilla/firefox",
        ".mozilla/firefox",
        "librewolf",
    ];
    const BROWSER_FILES: &[&str] = &[
        "login data",
        "login data for account",
        "cookies",
        "local state",
        "web data",
        "logins.json",
        "key4.db",
        "key3.db",
        "cookies.sqlite",
        "signons.sqlite",
    ];
    if BROWSERS.iter().any(|browser| path.contains(browser)) && BROWSER_FILES.contains(&name) {
        reasons.push(Reason::BrowserData);
    }
    const WALLET_EXTENSIONS: &[&str] = &[
        "nkbihfbeogaeaoehlefnkodbefgpgknn",
        "bfnaelmomeimhlpmgjnjophhpkkoljpa",
        "hnfanknocfeofbddgcijnmhnfnkdnaad",
        "fhbohimaelbohpjbbldcngcnapndodjp",
        "egjidjbpglichdcondbcbdnbeeppgdph",
    ];
    const WALLETS: &[&str] = &[
        "exodus/exodus.wallet",
        "electrum/wallets",
        "/atomic/local storage",
        "ethereum/keystore",
        "bitcoin/wallets",
        "/monero/",
        "guarda/local storage",
        "coinomi/coinomi/wallets",
    ];
    if name == "wallet.dat" || WALLETS.iter().any(|wallet| path.contains(wallet)) || WALLET_EXTENSIONS.iter().any(|id| path.contains(id)) {
        reasons.push(Reason::CryptoWallet);
    }
    if path.contains("discord") && (path.contains("local storage") || path.contains("leveldb")) {
        reasons.push(Reason::DiscordData);
    }
    if path.contains("telegram desktop/tdata") || path.contains("/tdata/") || path.contains("signal/sql") {
        reasons.push(Reason::MessengerData);
    }
    const LAUNCHER_FILES: &[&str] = &[
        "launcher_accounts.json",
        "launcher_accounts_microsoft_store.json",
        "launcher_msa_credentials.bin",
        "launcher_msa_credentials_microsoft_store.bin",
    ];
    const LAUNCHERS: &[&str] = &[
        "prismlauncher",
        "multimc",
        "polymc",
        "atlauncher",
        ".lunarclient",
        "feather",
        "tlauncher",
        "badlion",
        "gdlauncher",
        "modrinthapp",
        "com.modrinth.theseus",
    ];
    let launcher_accounts = LAUNCHER_FILES.contains(&name)
        || (LAUNCHERS.iter().any(|launcher| path.contains(launcher)) && name.contains("account"))
        || (path.contains("lodestone") && name == "credentials.json");
    if launcher_accounts {
        reasons.push(Reason::LauncherAccounts);
    }
    const CREDENTIALS: &[&str] = &[
        "/.ssh/",
        "/.gnupg/",
        "/.aws/credentials",
        "/.git-credentials",
        "/.netrc",
        "/.docker/config.json",
        "/library/keychains/",
        "filezilla/recentservers.xml",
        "filezilla/sitemanager.xml",
        "steam/config/loginusers.vdf",
        "steam/config/config.vdf",
    ];
    if CREDENTIALS.iter().any(|place| path.contains(place)) || (path.contains("steam") && name.starts_with("ssfn")) {
        reasons.push(Reason::Credentials);
    }
    const STARTUP: &[&str] = &[
        "/start menu/programs/startup",
        "/.config/autostart",
        "/library/launchagents",
        "/library/launchdaemons",
        "/.config/systemd/user",
        "/etc/systemd/",
        "/etc/cron",
        "/var/spool/cron",
        "/etc/init.d/",
    ];
    const SHELL_FILES: &[&str] = &[".bashrc", ".bash_profile", ".profile", ".zshrc", ".zprofile", "config.fish"];
    if STARTUP.iter().any(|place| path.contains(place)) || SHELL_FILES.contains(&name) {
        reasons.push(Reason::StartupLocation);
    }
    reasons
}

const KNOWN_HOSTS: &[&str] = &[
    "modrinth.com",
    "curseforge.com",
    "forgecdn.net",
    "github.com",
    "githubusercontent.com",
    "github.io",
    "mojang.com",
    "minecraft.net",
    "minecraftservices.com",
    "xboxlive.com",
    "live.com",
    "microsoft.com",
    "fabricmc.net",
    "quiltmc.org",
    "minecraftforge.net",
    "neoforged.net",
    "maven.apache.org",
    "maven.org",
    "optifine.net",
    "essential.gg",
    "minecraft.wiki",
];

const PASTE_OR_TUNNEL: &[&str] = &[
    "pastebin.com",
    "paste.ee",
    "hastebin.com",
    "hastebin.skyra.pw",
    "rentry.co",
    "rentry.org",
    "ghostbin.com",
    "transfer.sh",
    "ngrok.io",
    "ngrok.app",
    "ngrok-free.app",
    "trycloudflare.com",
    "serveo.net",
    "loca.lt",
    "pipedream.net",
    "webhook.site",
    "requestbin.com",
    "file.io",
    "gofile.io",
    "anonfiles.com",
    "0x0.st",
];

const IP_LOOKUP: &[&str] = &[
    "api.ipify.org",
    "api64.ipify.org",
    "ipinfo.io",
    "ip-api.com",
    "ifconfig.me",
    "icanhazip.com",
    "checkip.amazonaws.com",
    "ipapi.co",
    "myexternalip.com",
    "wtfismyip.com",
    "ident.me",
];

/// Whether `host` is `domain` or one of its subdomains.
fn under(host: &str, domain: &str) -> bool {
    host == domain || host.strip_suffix(domain).is_some_and(|rest| rest.ends_with('.'))
}

fn network(operation: &str, target: &str) -> Vec<Reason> {
    let Some(address) = Address::parse(operation, target) else {
        return vec![Reason::UnknownHost];
    };
    let host = address.host.as_str();
    let mut reasons = Vec::new();
    if (under(host, "discord.com") || under(host, "discordapp.com")) && address.path.starts_with("/api/webhooks") {
        reasons.push(Reason::DiscordWebhook);
    }
    if host == "api.telegram.org" {
        reasons.push(Reason::TelegramBot);
    }
    if PASTE_OR_TUNNEL.iter().any(|domain| under(host, domain)) {
        reasons.push(Reason::PasteOrTunnel);
    }
    if IP_LOOKUP.iter().any(|domain| under(host, domain)) {
        reasons.push(Reason::IpLookup);
    }
    if local(host) {
        reasons.push(Reason::LocalAddress);
        return reasons;
    }
    if address.scheme.as_deref() == Some("http") {
        reasons.push(Reason::PlainHttp);
    }
    if let Some(port) = address.port
        && !matches!(port, 80 | 443 | 25565)
    {
        reasons.push(Reason::UnusualPort);
    }
    if ip_literal(host) {
        reasons.push(Reason::RawAddress);
    } else if KNOWN_HOSTS.iter().any(|domain| under(host, domain)) {
        reasons.push(Reason::KnownHost);
    } else if reasons.is_empty() {
        // A host another rule already named (a webhook, a paste site) needs no second, weaker line.
        reasons.push(Reason::UnknownHost);
    }
    reasons
}

/// The parts of a network target the rules read.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Address {
    scheme: Option<String>,
    host: String,
    port: Option<u16>,
    path: String,
}

impl Address {
    /// A request is a URL, a connect is `host:port` (an IPv6 host in brackets), and a lookup is a host name.
    fn parse(operation: &str, target: &str) -> Option<Self> {
        let target = target.trim();
        if operation == "resolve" {
            return Some(Self {
                scheme: None,
                host: target.trim_matches(['[', ']']).to_lowercase(),
                port: None,
                path: String::new(),
            });
        }
        let (scheme, rest) = match target.split_once("://") {
            Some((scheme, rest)) => (Some(scheme.to_lowercase()), rest),
            None => (None, target),
        };
        let authority_end = rest.find(['/', '?']).unwrap_or(rest.len());
        let (authority, path) = rest.split_at(authority_end);
        let authority = authority.rsplit('@').next().unwrap_or(authority);
        let (host, port) = if let Some(inner) = authority.strip_prefix('[') {
            let (host, after) = inner.split_once(']')?;
            (host, after.strip_prefix(':').and_then(|port| port.parse().ok()))
        } else {
            match authority.rsplit_once(':') {
                Some((host, port)) if !host.contains(':') => (host, port.parse().ok()),
                _ => (authority, None),
            }
        };
        if host.is_empty() {
            return None;
        }
        Some(Self {
            scheme,
            host: host.to_lowercase(),
            port,
            path: path.to_owned(),
        })
    }
}

fn ip_literal(host: &str) -> bool {
    host.parse::<std::net::IpAddr>().is_ok()
}

fn local(host: &str) -> bool {
    if host == "localhost" || host.ends_with(".localhost") || host.ends_with(".local") {
        return true;
    }
    match host.parse::<std::net::IpAddr>() {
        Ok(std::net::IpAddr::V4(ip)) => ip.is_loopback() || ip.is_private() || ip.is_link_local() || ip.is_unspecified(),
        Ok(std::net::IpAddr::V6(ip)) => ip.is_loopback() || ip.is_unspecified() || (ip.segments()[0] & 0xfe00) == 0xfc00,
        Err(_) => false,
    }
}

const SHELLS: &[&str] = &[
    "cmd",
    "powershell",
    "pwsh",
    "sh",
    "bash",
    "zsh",
    "dash",
    "fish",
    "wscript",
    "cscript",
    "mshta",
    "regsvr32",
    "schtasks",
    "reg",
    "curl",
    "wget",
    "certutil",
    "bitsadmin",
    "osascript",
    "launchctl",
    "crontab",
    "systemctl",
    "nohup",
    "python",
    "python3",
    "perl",
];

const LINK_OPENERS: &[&str] = &["xdg-open", "open", "explorer", "gio", "kde-open", "kde-open5"];

/// Programs that only report on the hardware, which renderers such as Sodium run to pick their workarounds.
const HARDWARE_QUERIES: &[&str] = &[
    "lspci",
    "lsusb",
    "nvidia-smi",
    "glxinfo",
    "vulkaninfo",
    "wmic",
    "system_profiler",
    "sysctl",
    "ioreg",
    "uname",
    "sw_vers",
];

fn process(command: &str) -> Vec<Reason> {
    let program = first_word(command);
    let base = program.rsplit(['/', '\\']).next().unwrap_or(program).to_lowercase();
    let base = base.strip_suffix(".exe").unwrap_or(&base);
    if LINK_OPENERS.contains(&base) || (base == "rundll32" && command.to_lowercase().contains("url.dll")) {
        return vec![Reason::OpensLink];
    }
    if HARDWARE_QUERIES.contains(&base) {
        return vec![Reason::HardwareQuery];
    }
    if SHELLS.contains(&base) || base == "rundll32" {
        return vec![Reason::StartsShell];
    }
    vec![Reason::StartsProgram]
}

/// The program a command line starts: its first word, or its first quoted run.
fn first_word(command: &str) -> &str {
    let command = command.trim_start();
    if let Some(rest) = command.strip_prefix('"') {
        return rest.split('"').next().unwrap_or(rest);
    }
    command.split(' ').next().unwrap_or(command)
}

fn native(target: &str, context: &Context) -> Reason {
    if target.starts_with("lib:") {
        return Reason::NativeSystem;
    }
    let path = normal(target);
    if path.starts_with(&context.instance) || path.starts_with(&context.data_root) {
        Reason::NativeInside
    } else {
        Reason::NativeOutside
    }
}

#[cfg(test)]
#[path = "../../../tests/app/activity/risk.rs"]
mod tests;
