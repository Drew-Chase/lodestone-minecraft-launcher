use std::path::Path;

use super::*;

fn context() -> Context {
    Context::new(
        Path::new("/home/p/.local/share/lodestone/instances/SMP"),
        Path::new("/home/p/.local/share/lodestone"),
    )
}

fn score(kind: &str, operation: &str, target: &str) -> Assessment {
    assess(kind, operation, target, &context())
}

#[test]
fn levels_follow_the_score() {
    assert_eq!(Level::of(0), Level::None);
    assert_eq!(Level::of(10), Level::Low);
    assert_eq!(Level::of(30), Level::Medium);
    assert_eq!(Level::of(60), Level::High);
    assert_eq!(Level::of(85), Level::Critical);
    assert_eq!(Level::of(100), Level::Critical);
}

#[test]
fn reading_the_instances_own_files_scores_nothing() {
    let read = score("file", "read", "/home/p/.local/share/lodestone/instances/SMP/config/sodium.json");
    assert_eq!(read.score, 0);
    assert_eq!(read.reasons, [Reason::InsideInstance]);
}

#[test]
fn writing_into_the_mods_folder_is_high() {
    let write = score("file", "write", "/home/p/.local/share/lodestone/instances/SMP/mods/new.jar");
    assert_eq!(write.reasons[0], Reason::IntoModsFolder);
    assert_eq!(write.level(), Level::High);
}

#[test]
fn a_sibling_instance_is_outside() {
    let read = score("file", "read", "/home/p/.local/share/lodestone/instances/SMP2/options.txt");
    assert_eq!(read.reasons[0], Reason::LauncherFiles);
    let home = score("file", "read", "/home/p/notes.txt");
    assert_eq!(home.reasons, [Reason::OutsideInstance]);
    assert_eq!(home.level(), Level::Medium);
}

#[test]
fn stealer_targets_are_critical() {
    let cases = [
        ("/home/p/.config/google-chrome/Default/Login Data", Reason::BrowserData),
        (
            r"C:\Users\p\AppData\Local\Google\Chrome\User Data\Default\Network\Cookies",
            Reason::BrowserData,
        ),
        ("/home/p/.mozilla/firefox/x.default/logins.json", Reason::BrowserData),
        (
            r"C:\Users\p\AppData\Roaming\discord\Local Storage\leveldb\000003.log",
            Reason::DiscordData,
        ),
        ("/home/p/.minecraft/launcher_accounts.json", Reason::LauncherAccounts),
        ("/home/p/.local/share/PrismLauncher/accounts.json", Reason::LauncherAccounts),
        ("/home/p/.config/lodestone/credentials.json", Reason::LauncherAccounts),
        ("/home/p/.electrum/wallets/default_wallet", Reason::CryptoWallet),
        ("/home/p/.ssh/id_ed25519", Reason::Credentials),
        (r"C:\Users\p\AppData\Roaming\Telegram Desktop\tdata\key_datas", Reason::MessengerData),
    ];
    for (path, reason) in cases {
        let read = score("file", "read", path);
        assert_eq!(read.reasons[0], reason, "{path}");
        assert_eq!(read.level(), Level::Critical, "{path}");
    }
}

#[test]
fn startup_places_and_programs_written_outside_are_flagged() {
    let startup = score(
        "file",
        "write",
        r"C:\Users\p\AppData\Roaming\Microsoft\Windows\Start Menu\Programs\Startup\x.vbs",
    );
    assert_eq!(startup.reasons[0], Reason::StartupLocation);
    let program = score("file", "write", "/tmp/payload.exe");
    assert_eq!(program.reasons[0], Reason::Executable);
    let jar = score("file", "write", "/tmp/x.jar");
    assert_eq!(jar.reasons[0], Reason::JarOutsideMods);
    let deleted = score("file", "delete", "/home/p/Documents/a.txt");
    assert_eq!(deleted.reasons[0], Reason::DeleteOutside);
}

#[test]
fn network_targets_score_by_where_they_go() {
    assert_eq!(
        score("network", "request", "https://api.modrinth.com/v2/project").reasons,
        [Reason::KnownHost]
    );
    assert_eq!(score("network", "resolve", "cdn.modrinth.com").reasons, [Reason::KnownHost]);
    assert_eq!(
        score("network", "request", "https://stats.example.org/ping").reasons,
        [Reason::UnknownHost]
    );
    let http = score("network", "request", "http://example.org/x");
    assert_eq!(http.reasons[0], Reason::PlainHttp);
    let ip = score("network", "connect", "45.33.32.156:4444");
    assert_eq!(ip.reasons, [Reason::RawAddress, Reason::UnusualPort]);
    let lan = score("network", "connect", "192.168.1.5:25565");
    assert_eq!(lan.reasons, [Reason::LocalAddress]);
    let v6 = score("network", "connect", "[::1]:25565");
    assert_eq!(v6.reasons, [Reason::LocalAddress]);
}

#[test]
fn exfiltration_endpoints_are_critical_or_high() {
    let webhook = score("network", "request", "https://discord.com/api/webhooks/1/abc?…");
    assert_eq!(webhook.reasons[0], Reason::DiscordWebhook);
    assert_eq!(webhook.level(), Level::Critical);
    assert_eq!(
        score("network", "request", "https://discord.com/channels/1").reasons,
        [Reason::UnknownHost]
    );
    assert_eq!(
        score("network", "request", "https://api.telegram.org/bot1/sendMessage").reasons[0],
        Reason::TelegramBot
    );
    assert_eq!(score("network", "resolve", "pastebin.com").reasons[0], Reason::PasteOrTunnel);
    assert_eq!(score("network", "request", "https://api.ipify.org").reasons[0], Reason::IpLookup);
    // A look-alike domain is not the real one.
    assert_eq!(score("network", "resolve", "notmodrinth.com").reasons, [Reason::UnknownHost]);
}

#[test]
fn programs_score_by_what_they_run() {
    assert_eq!(score("process", "start", "xdg-open https://example.org").reasons, [Reason::OpensLink]);
    assert_eq!(
        score("process", "start", "rundll32 url.dll,FileProtocolHandler https://x").reasons,
        [Reason::OpensLink]
    );
    assert_eq!(
        score("process", "start", r#""C:\Windows\System32\cmd.exe" /c whoami"#).reasons,
        [Reason::StartsShell]
    );
    assert_eq!(score("process", "start", "/usr/bin/curl -o x http://y").reasons, [Reason::StartsShell]);
    assert_eq!(score("process", "start", "/opt/tool/run").reasons, [Reason::StartsProgram]);
}

#[test]
fn native_code_and_remote_code() {
    assert_eq!(score("native", "load", "lib:jinput").reasons, [Reason::NativeSystem]);
    assert_eq!(
        score("native", "load", "/home/p/.local/share/lodestone/instances/SMP/natives/x.so").reasons,
        [Reason::NativeInside]
    );
    assert_eq!(score("native", "load", "/tmp/abc/x.so").reasons, [Reason::NativeOutside]);
    let remote = score("code", "load", "https://example.org/x.jar");
    assert_eq!(remote.reasons, [Reason::RemoteCode]);
    assert_eq!(remote.level(), Level::Critical);
    assert_eq!(score("other", "x", "y").score, 0);
}

#[test]
fn reasons_come_heaviest_first_and_the_score_is_the_heaviest() {
    let read = score("file", "read", "/home/p/.ssh/config");
    assert_eq!(read.reasons, [Reason::Credentials, Reason::OutsideInstance]);
    assert_eq!(read.score, Reason::Credentials.weight());
}

#[test]
fn the_games_natives_and_hardware_queries_seen_in_a_real_run_stay_low() {
    // A real Fabric 1.21.1 run: LWJGL unpacked GLFW on a thread with Mod Menu on its stack, and Sodium ran lspci.
    let natives = score(
        "file",
        "write",
        "/home/p/.local/share/lodestone/meta/natives/fabric-loader-0.20.1-1.21.1/libglfw.so",
    );
    assert_eq!(natives.reasons, [Reason::GameNatives]);
    assert_eq!(natives.level(), Level::None);
    let lspci = score("process", "start", "lspci -vmm -d 10de:2c02");
    assert_eq!(lspci.reasons, [Reason::HardwareQuery]);
    assert_eq!(lspci.level(), Level::Low);
}

#[test]
fn reading_system_information_is_low_but_writing_there_is_not() {
    // Sodium read every /sys/bus/pci/devices/*/class in a real Fabric run to find the GPU.
    assert_eq!(
        score("file", "read", "/sys/bus/pci/devices/0000:0b:00.0/class").reasons,
        [Reason::HardwareQuery]
    );
    assert_eq!(score("file", "list", "/sys/bus/pci/devices").reasons, [Reason::HardwareQuery]);
    assert_eq!(score("file", "read", "/proc/cpuinfo").level(), Level::Low);
    assert_ne!(score("file", "write", "/proc/sys/kernel/x").reasons, [Reason::HardwareQuery]);
}
