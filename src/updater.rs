// GitHub Releases updater. Renderer messages never supply URLs or install paths.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    process::{Command, Stdio},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use crate::app::{HostEvent, HostEventSender};

pub const REPOSITORY: &str = "mrbinh008/chatwork-rust";
const MAX_PACKAGE: u64 = 1_073_741_824;
const MAX_RELEASES_JSON: usize = 4 * 1024 * 1024;
const MAX_NEWER_VERSIONS: usize = 3;
const MAX_ROLLBACK_VERSIONS: usize = 2;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ReleaseOption {
    pub version: String,
    pub notes: String,
    pub release_url: String,
    pub is_current: bool,
    pub is_latest: bool,
    pub is_downgrade: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
    pub phase: &'static str,
    pub current_version: String,
    pub version: Option<String>,
    pub notes: String,
    pub release_url: Option<String>,
    pub progress: u8,
    pub message: String,
    pub open: bool,
    pub available_versions: Vec<ReleaseOption>,
    pub selected_version: Option<String>,
}

impl Default for Status {
    fn default() -> Self {
        Self {
            phase: "idle",
            current_version: crate::app::APP_VERSION.into(),
            version: None,
            notes: String::new(),
            release_url: None,
            progress: 0,
            message: String::new(),
            open: false,
            available_versions: Vec::new(),
            selected_version: None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Offer {
    pub version: String,
    pub notes: String,
    pub release_url: String,
    asset: Asset,
}

#[derive(Debug, Clone)]
pub struct CheckResult {
    pub latest_upgrade: Option<Offer>,
    pub offers: Vec<Offer>,
}

#[derive(Debug, Clone)]
pub struct Staged {
    pub directory: PathBuf,
    pub version: String,
    pub digest: String,
}

#[derive(Debug, Clone)]
pub enum Event {
    Checked(Result<CheckResult, String>),
    Progress(u8),
    Downloaded(Result<Staged, String>),
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    html_url: String,
    assets: Vec<Asset>,
}

#[derive(Debug, Clone, Deserialize)]
struct Asset {
    name: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Clone, Copy)]
pub enum Platform {
    WindowsX64,
    Mac,
}

fn platform() -> Result<Platform, String> {
    if cfg!(all(windows, target_arch = "x86_64")) {
        Ok(Platform::WindowsX64)
    } else if cfg!(target_os = "macos") {
        Ok(Platform::Mac)
    } else {
        Err("Chưa hỗ trợ cập nhật tự động trên nền tảng này.".into())
    }
}

fn version(value: &str) -> Option<(u64, u64, u64)> {
    let value = value.strip_prefix('v').unwrap_or(value);
    let parts: Vec<_> = value.split('.').collect();
    if parts.len() != 3
        || parts.iter().any(|p| {
            p.is_empty()
                || !p.bytes().all(|c| c.is_ascii_digit())
                || (p.len() > 1 && p.starts_with('0'))
        })
    {
        return None;
    }
    Some((parts[0].parse().ok()?, parts[1].parse().ok()?, parts[2].parse().ok()?))
}

fn parse_offer_from_release(release: Release, platform: Platform) -> Result<Option<Offer>, String> {
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let parsed = version(&release.tag_name).ok_or("Tag release phải có dạng vX.Y.Z.")?;
    let normalized = format!("{}.{}.{}", parsed.0, parsed.1, parsed.2);
    let suffix = match platform {
        Platform::WindowsX64 => "Windows-x64.zip",
        Platform::Mac => "macOS-Universal.tar.gz",
    };
    let name = format!("THK-Chat-v{normalized}-{suffix}");
    let asset = release
        .assets
        .into_iter()
        .find(|a| a.name == name)
        .ok_or_else(|| {
            format!("Release {normalized} chưa có gói {suffix}. Vui lòng kiểm tra lại sau.")
        })?;
    let prefix = format!(
        "https://github.com/{REPOSITORY}/releases/download/{}/",
        release.tag_name
    );
    if asset.browser_download_url != format!("{prefix}{name}")
        || release.html_url
            != format!("https://github.com/{REPOSITORY}/releases/tag/{}", release.tag_name)
    {
        return Err("Đường dẫn cập nhật không thuộc GitHub Releases của THK-Chat.".into());
    }
    if asset.size == 0 || asset.size > MAX_PACKAGE {
        return Err("Kích thước gói cập nhật không hợp lệ.".into());
    }
    let digest = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .unwrap_or("");
    if digest.len() != 64 || !digest.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(
            "Asset release chưa có SHA-256 hợp lệ. Hãy upload lại gói trên GitHub Releases.".into(),
        );
    }
    Ok(Some(Offer {
        version: normalized,
        notes: release
            .body
            .unwrap_or_default()
            .chars()
            .take(16_000)
            .collect(),
        release_url: release.html_url,
        asset,
    }))
}

fn curate_offers(offers: Vec<Offer>, current: &str) -> Result<CheckResult, String> {
    let current_ver = version(current).ok_or("Phiên bản hiện tại không hợp lệ.")?;
    let mut keyed: Vec<((u64, u64, u64), Offer)> = offers
        .into_iter()
        .filter_map(|offer| version(&offer.version).map(|ver| (ver, offer)))
        .collect();
    keyed.sort_by(|a, b| b.0.cmp(&a.0));

    let mut deduped: Vec<((u64, u64, u64), Offer)> = Vec::with_capacity(keyed.len());
    for item in keyed {
        if deduped.last().is_some_and(|(prev, _)| *prev == item.0) {
            continue;
        }
        deduped.push(item);
    }

    let mut newer = Vec::new();
    let mut same = Vec::new();
    let mut older = Vec::new();
    for (ver, offer) in deduped {
        if ver > current_ver {
            if newer.len() < MAX_NEWER_VERSIONS {
                newer.push(offer);
            }
        } else if ver == current_ver {
            if same.is_empty() {
                same.push(offer);
            }
        } else if older.len() < MAX_ROLLBACK_VERSIONS {
            older.push(offer);
        }
    }

    let latest_upgrade = newer.first().cloned();
    let mut curated = Vec::with_capacity(newer.len() + same.len() + older.len());
    curated.extend(newer);
    curated.extend(same);
    curated.extend(older);
    Ok(CheckResult {
        latest_upgrade,
        offers: curated,
    })
}

fn parse_releases(json: &[u8], current: &str, platform: Platform) -> Result<CheckResult, String> {
    let _ = version(current).ok_or("Phiên bản hiện tại không hợp lệ.")?;
    let releases: Vec<Release> = serde_json::from_slice(json)
        .map_err(|_| "GitHub trả về dữ liệu phiên bản không hợp lệ.")?;
    let mut valid_offers = Vec::new();
    let mut first_error: Option<String> = None;
    for release in releases {
        match parse_offer_from_release(release, platform) {
            Ok(Some(offer)) => valid_offers.push(offer),
            Ok(None) => {}
            Err(err) => {
                if first_error.is_none() {
                    first_error = Some(err);
                }
            }
        }
    }
    if valid_offers.is_empty() {
        if let Some(err) = first_error {
            return Err(err);
        }
        return Ok(CheckResult {
            latest_upgrade: None,
            offers: Vec::new(),
        });
    }
    curate_offers(valid_offers, current)
}

fn parse_single_release(
    json: &[u8],
    current: &str,
    platform: Platform,
) -> Result<CheckResult, String> {
    let _ = version(current).ok_or("Phiên bản hiện tại không hợp lệ.")?;
    let release: Release = serde_json::from_slice(json)
        .map_err(|_| "GitHub trả về dữ liệu phiên bản không hợp lệ.")?;
    match parse_offer_from_release(release, platform)? {
        Some(offer) => curate_offers(vec![offer], current),
        None => Ok(CheckResult {
            latest_upgrade: None,
            offers: Vec::new(),
        }),
    }
}

fn build_release_options(offers: &[Offer], current_version: &str) -> Vec<ReleaseOption> {
    let current_ver = version(current_version);
    let highest_ver = offers.iter().filter_map(|o| version(&o.version)).max();
    offers
        .iter()
        .map(|o| {
            let o_ver = version(&o.version);
            ReleaseOption {
                version: o.version.clone(),
                notes: o.notes.clone(),
                release_url: o.release_url.clone(),
                is_current: o.version == current_version,
                is_latest: highest_ver.is_some() && o_ver == highest_ver,
                is_downgrade: match (o_ver, current_ver) {
                    (Some(ov), Some(cv)) => ov < cv,
                    _ => false,
                },
            }
        })
        .collect()
}

#[derive(Debug)]
pub struct Controller {
    pub status: Status,
    offer: Option<Offer>,
    offers: Vec<Offer>,
    staged: Option<Staged>,
    busy: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self {
            status: Status::default(),
            offer: None,
            offers: Vec::new(),
            staged: None,
            busy: false,
        }
    }

    /// Check GitHub Releases and emit `Event` via a custom callback.
    pub fn check_with<F>(&mut self, interactive: bool, emit: F)
    where
        F: Fn(Event) + Send + Sync + 'static,
    {
        self.status.open = interactive;
        if self.busy {
            return;
        }
        if !interactive && self.staged.is_some() {
            self.status.phase = "ready";
            return;
        }
        self.busy = true;
        self.status.phase = "checking";
        self.status.message.clear();
        std::thread::spawn(move || {
            emit(Event::Checked(fetch_releases()));
        });
    }

    /// Download and SHA-256 verify the currently selected offered package, emitting progress and result via `emit`.
    pub fn download_with<F>(&mut self, emit: F)
    where
        F: Fn(Event) + Send + Sync + 'static,
    {
        self.status.open = true;
        if self.busy {
            return;
        }
        let Some(offer) = self.offer.clone() else {
            return;
        };
        if self
            .staged
            .as_ref()
            .is_some_and(|staged| staged.version == offer.version)
        {
            self.status.phase = "ready";
            self.status.progress = 100;
            return;
        }
        self.staged = None;
        self.busy = true;
        self.status.phase = "downloading";
        self.status.progress = 0;
        self.status.message.clear();
        std::thread::spawn(move || {
            let result = stage(&offer, |p| emit(Event::Progress(p)));
            emit(Event::Downloaded(result));
        });
    }

    /// Select any version from the fetched release list (upgrade, current, or rollback to one of the 2 previous versions).
    pub fn select_version(&mut self, target_version: &str) -> bool {
        if self.busy {
            return false;
        }
        let Some(offer) = self
            .offers
            .iter()
            .find(|o| o.version == target_version)
            .cloned()
        else {
            return false;
        };

        self.status.selected_version = Some(offer.version.clone());
        self.status.notes = offer.notes.clone();
        self.status.release_url = Some(offer.release_url.clone());
        self.status.message.clear();

        if self
            .staged
            .as_ref()
            .is_some_and(|staged| staged.version != offer.version)
        {
            self.staged = None;
        }

        if offer.version == self.status.current_version {
            self.offer = None;
            self.status.version = None;
            self.status.phase = "current";
            self.status.progress = 0;
        } else {
            let is_ready = self
                .staged
                .as_ref()
                .is_some_and(|staged| staged.version == offer.version);
            self.status.version = Some(offer.version.clone());
            self.offer = Some(offer);
            self.status.phase = if is_ready { "ready" } else { "available" };
            self.status.progress = if is_ready { 100 } else { 0 };
        }
        true
    }

    /// Check for updates and push `HostEvent::UpdaterEvent` into the Iced Native UI channel.
    pub fn check_host(&mut self, interactive: bool, sender: HostEventSender) {
        self.check_with(interactive, move |event| {
            let _ = sender.send(HostEvent::UpdaterEvent(event));
        });
    }

    /// Download the available update and push `HostEvent::UpdaterEvent` progress/completion into Iced.
    pub fn download_host(&mut self, sender: HostEventSender) {
        self.download_with(move |event| {
            let _ = sender.send(HostEvent::UpdaterEvent(event));
        });
    }

    /// Check for updates (preserved for `--legacy-webview` using `tao::event_loop::EventLoopProxy`).
    pub fn check(
        &mut self,
        interactive: bool,
        proxy: tao::event_loop::EventLoopProxy<crate::UserEvent>,
    ) {
        self.check_with(interactive, move |event| {
            let _ = proxy.send_event(crate::UserEvent::Updater(event));
        });
    }

    /// Download the available update (preserved for `--legacy-webview`).
    pub fn download(&mut self, proxy: tao::event_loop::EventLoopProxy<crate::UserEvent>) {
        self.download_with(move |event| {
            let _ = proxy.send_event(crate::UserEvent::Updater(event));
        });
    }

    pub fn handle(&mut self, event: Event) {
        self.status.open = false;
        match event {
            Event::Progress(p) => self.status.progress = p,
            Event::Checked(result) => {
                self.busy = false;
                match result {
                    Ok(check) => {
                        self.offers = check.offers;
                        self.status.available_versions =
                            build_release_options(&self.offers, &self.status.current_version);
                        self.status.message.clear();
                        if let Some(upgrade) = check.latest_upgrade {
                            let is_ready = self
                                .staged
                                .as_ref()
                                .is_some_and(|staged| staged.version == upgrade.version);
                            if !is_ready {
                                self.staged = None;
                            }
                            self.status.phase = if is_ready { "ready" } else { "available" };
                            self.status.progress = if is_ready { 100 } else { 0 };
                            self.status.version = Some(upgrade.version.clone());
                            self.status.selected_version = Some(upgrade.version.clone());
                            self.status.notes = upgrade.notes.clone();
                            self.status.release_url = Some(upgrade.release_url.clone());
                            self.offer = Some(upgrade);
                        } else {
                            self.offer = None;
                            self.staged = None;
                            self.status.phase = "current";
                            self.status.progress = 0;
                            self.status.version = None;
                            self.status.selected_version =
                                Some(self.status.current_version.clone());
                            if let Some(current_offer) = self
                                .offers
                                .iter()
                                .find(|o| o.version == self.status.current_version)
                            {
                                self.status.notes = current_offer.notes.clone();
                                self.status.release_url = Some(current_offer.release_url.clone());
                            } else {
                                self.status.notes.clear();
                                self.status.release_url = None;
                            }
                        }
                    }
                    Err(error) => self.fail(error),
                }
            }
            Event::Downloaded(result) => {
                self.busy = false;
                match result {
                    Ok(staged) => {
                        self.status.version = Some(staged.version.clone());
                        self.status.selected_version = Some(staged.version.clone());
                        self.staged = Some(staged);
                        self.status.phase = "ready";
                        self.status.progress = 100;
                    }
                    Err(error) => self.fail(error),
                }
            }
        }
    }

    pub fn fail(&mut self, error: String) {
        tracing::warn!("Updater: {}", error);
        self.status.phase = "error";
        self.status.message = error;
        self.busy = false;
    }

    pub fn install(&mut self) -> Result<(), String> {
        if self.status.phase != "ready" || self.busy {
            return Err("Bản cập nhật chưa sẵn sàng hoặc đang được cài đặt.".into());
        }
        let staged = self
            .staged
            .as_ref()
            .ok_or("Chưa có gói cập nhật đã xác minh.")?;
        let mut cmd = helper(staged, "Install")?;
        #[cfg(windows)]
        cmd.arg("-ParentPid")
            .arg(std::process::id().to_string())
            .arg("-Restart");
        #[cfg(target_os = "macos")]
        cmd.arg(std::process::id().to_string()).arg("restart");
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd.spawn()
            .map_err(|e| format!("Không khởi động được trình cập nhật: {e}"))?;
        self.status.phase = "installing";
        self.busy = true;
        Ok(())
    }

    pub fn previous_result(&mut self) {
        let Ok(path) = result_file() else {
            return;
        };
        let Ok(bytes) = fs::read(&path) else {
            return;
        };
        let _ = fs::remove_file(&path);
        let bytes = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&bytes);
        if let Ok(result) = serde_json::from_slice::<serde_json::Value>(bytes) {
            if result["status"] == "error" {
                self.fail(
                    result["message"]
                        .as_str()
                        .unwrap_or("Cập nhật chưa hoàn tất; phiên bản trước đã được giữ lại.")
                        .to_string(),
                );
                self.status.open = true;
            }
        }
    }
}

fn command(program: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut command = Command::new(program);
        command.creation_flags(0x0800_0000);
        command
    }
    #[cfg(not(windows))]
    {
        Command::new(program)
    }
}

fn curl() -> Command {
    let mut cmd = command(if cfg!(windows) {
        "C:\\Windows\\System32\\curl.exe"
    } else {
        "/usr/bin/curl"
    });
    cmd.args([
        "--silent",
        "--show-error",
        "--fail",
        "--location",
        "--proto",
        "=https",
        "--proto-redir",
        "=https",
        "--connect-timeout",
        "15",
        "--user-agent",
        concat!("THK-Chat/", env!("CARGO_PKG_VERSION")),
    ]);
    cmd
}

fn fetch_releases() -> Result<CheckResult, String> {
    let platform = platform()?;
    let list_output = curl()
        .args([
            "--max-time",
            "30",
            "--max-filesize",
            &MAX_RELEASES_JSON.to_string(),
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "X-GitHub-Api-Version: 2022-11-28",
            &format!("https://api.github.com/repos/{REPOSITORY}/releases?per_page=15"),
        ])
        .output();

    if let Ok(output) = list_output {
        if output.status.success() && output.stdout.len() <= MAX_RELEASES_JSON {
            if let Ok(result) = parse_releases(&output.stdout, crate::app::APP_VERSION, platform) {
                if !result.offers.is_empty() {
                    return Ok(result);
                }
            }
        }
    }

    // Fallback to `/releases/latest` if the list endpoint fails or returned no valid release.
    let output = curl()
        .args([
            "--max-time",
            "30",
            "--max-filesize",
            "1048576",
            "--header",
            "Accept: application/vnd.github+json",
            "--header",
            "X-GitHub-Api-Version: 2022-11-28",
            &format!("https://api.github.com/repos/{REPOSITORY}/releases/latest"),
        ])
        .output()
        .map_err(|e| format!("Không kết nối được GitHub: {e}"))?;
    if !output.status.success() {
        return Err(
            "Không đọc được GitHub Releases. Kiểm tra mạng và bảo đảm repository/release đã được công khai."
                .into(),
        );
    }
    if output.stdout.len() > 1_048_576 {
        return Err("Dữ liệu GitHub Releases quá lớn.".into());
    }
    parse_single_release(&output.stdout, crate::app::APP_VERSION, platform)
}

fn updates_dir() -> Result<PathBuf, String> {
    let directory = crate::config::AppConfig::config_path()
        .parent()
        .ok_or("Không tìm thấy thư mục cấu hình.")?
        .join("updates");
    fs::create_dir_all(&directory).map_err(|e| e.to_string())?;
    std::path::absolute(directory).map_err(|e| e.to_string())
}

fn result_file() -> Result<PathBuf, String> {
    Ok(updates_dir()?.join("last-result.json"))
}

fn stage(offer: &Offer, progress: impl Fn(u8)) -> Result<Staged, String> {
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let directory = updates_dir()?.join(format!("{}-{stamp}", offer.version));
    fs::create_dir(&directory).map_err(|e| e.to_string())?;
    let archive = directory.join("package.part");
    let mut child = curl()
        .args([
            "--max-time",
            "900",
            "--max-filesize",
            &offer.asset.size.to_string(),
            "--output",
        ])
        .arg(&archive)
        .arg(&offer.asset.browser_download_url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("Không tải được bản cập nhật: {e}"))?;
    let mut last = 255;
    loop {
        if child.try_wait().map_err(|e| e.to_string())?.is_some() {
            break;
        }
        let bytes = fs::metadata(&archive).map(|m| m.len()).unwrap_or(0);
        let percent = ((bytes.saturating_mul(100) / offer.asset.size).min(99)) as u8;
        if percent != last {
            progress(percent);
            last = percent;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    let output = child.wait_with_output().map_err(|e| e.to_string())?;
    if !output.status.success()
        || fs::metadata(&archive).map(|m| m.len()).unwrap_or(0) != offer.asset.size
    {
        let _ = fs::remove_file(&archive);
        return Err("Tải bản cập nhật chưa hoàn tất. Vui lòng thử lại.".into());
    }
    fs::rename(&archive, directory.join("package.download")).map_err(|e| e.to_string())?;
    let staged = Staged {
        directory,
        version: offer.version.clone(),
        digest: offer
            .asset
            .digest
            .as_deref()
            .unwrap_or("")
            .trim_start_matches("sha256:")
            .to_ascii_lowercase(),
    };
    let output = helper(&staged, "Prepare")?
        .output()
        .map_err(|e| e.to_string())?;
    if !output.status.success() {
        return Err(format!(
            "Không xác minh được gói cập nhật: {}",
            String::from_utf8_lossy(&output.stderr)
                .chars()
                .take(1400)
                .collect::<String>()
        ));
    }
    progress(100);
    Ok(staged)
}

fn install_directory() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    {
        let bundle = exe.ancestors().nth(3).ok_or("Không tìm thấy app bundle.")?;
        if bundle.extension().and_then(|s| s.to_str()) != Some("app") {
            return Err("Hãy chạy bản THK-Chat.app trong Applications để cập nhật.".into());
        }
        Ok(bundle.to_path_buf())
    }
    #[cfg(not(target_os = "macos"))]
    {
        if exe.file_name().and_then(|s| s.to_str()) != Some("THK-Chat.exe") {
            return Err("Hãy chạy bản đóng gói THK-Chat.exe để cập nhật.".into());
        }
        Ok(exe
            .parent()
            .ok_or("Không tìm thấy thư mục app.")?
            .to_path_buf())
    }
}

fn helper(staged: &Staged, mode: &str) -> Result<Command, String> {
    #[cfg(target_os = "macos")]
    {
        let path = staged.directory.join("update.sh");
        fs::write(&path, include_str!("../ota/macos-update.sh")).map_err(|e| e.to_string())?;
        let mut cmd = command("/bin/sh");
        cmd.arg(path)
            .arg(mode)
            .arg(&staged.directory)
            .arg(install_directory()?)
            .arg(&staged.version)
            .arg(&staged.digest)
            .arg(result_file()?);
        Ok(cmd)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let path = staged.directory.join("update.ps1");
        fs::write(&path, include_str!("../ota/windows-update.ps1")).map_err(|e| e.to_string())?;
        let mut cmd = command("C:\\Windows\\System32\\WindowsPowerShell\\v1.0\\powershell.exe");
        cmd.args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(path)
            .arg("-Mode")
            .arg(mode)
            .arg("-WorkDir")
            .arg(&staged.directory)
            .arg("-InstallDir")
            .arg(install_directory()?)
            .arg("-Version")
            .arg(&staged.version)
            .arg("-ExpectedHash")
            .arg(&staged.digest)
            .arg("-ResultFile")
            .arg(result_file()?);
        Ok(cmd)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release_with_notes(tag: &str, suffix: &str, notes: &str) -> serde_json::Value {
        let name = format!("THK-Chat-{tag}-{suffix}");
        serde_json::json!({
            "tag_name": tag,
            "body": notes,
            "html_url": format!("https://github.com/{REPOSITORY}/releases/tag/{tag}"),
            "assets": [{
                "name": name,
                "browser_download_url": format!("https://github.com/{REPOSITORY}/releases/download/{tag}/{name}"),
                "size": 100,
                "digest": format!("sha256:{}", "a".repeat(64))
            }]
        })
    }

    fn release(tag: &str, suffix: &str) -> serde_json::Value {
        release_with_notes(tag, suffix, &format!("Release notes for {tag}"))
    }

    #[test]
    fn versions_are_numeric_and_never_auto_downgrade() {
        assert!(version("v2.10.0") > version("2.9.9"));
        for invalid in ["v2.0", "2.0.0-beta", "2.00.0", "../../2.0.0"] {
            assert!(version(invalid).is_none());
        }
        for current in ["2.27.0", "3.0.0"] {
            let check = parse_single_release(
                &serde_json::to_vec(&release("v2.27.0", "Windows-x64.zip")).unwrap(),
                current,
                Platform::WindowsX64,
            )
            .unwrap();
            assert!(check.latest_upgrade.is_none());
        }
    }

    #[test]
    fn selects_exact_platform_asset_and_requires_integrity() {
        let mut value = release("v2.27.0", "Windows-x64.zip");
        assert!(parse_single_release(
            &serde_json::to_vec(&value).unwrap(),
            "2.26.0",
            Platform::WindowsX64
        )
        .unwrap()
        .latest_upgrade
        .is_some());
        assert!(parse_single_release(
            &serde_json::to_vec(&value).unwrap(),
            "2.26.0",
            Platform::Mac
        )
        .is_err());
        value["assets"][0]["digest"] = serde_json::Value::Null;
        assert!(parse_single_release(
            &serde_json::to_vec(&value).unwrap(),
            "2.26.0",
            Platform::WindowsX64
        )
        .is_err());
    }

    #[test]
    fn refuses_prereleases_and_foreign_downloads() {
        let mut value = release("v2.27.0", "macOS-Universal.tar.gz");
        value["prerelease"] = true.into();
        let pre = parse_single_release(
            &serde_json::to_vec(&value).unwrap(),
            "2.26.0",
            Platform::Mac,
        )
        .unwrap();
        assert!(pre.latest_upgrade.is_none());
        assert!(pre.offers.is_empty());

        let mut draft = release("v2.27.0", "macOS-Universal.tar.gz");
        draft["draft"] = true.into();
        let dr = parse_single_release(
            &serde_json::to_vec(&draft).unwrap(),
            "2.26.0",
            Platform::Mac,
        )
        .unwrap();
        assert!(dr.latest_upgrade.is_none());
        assert!(dr.offers.is_empty());

        value["prerelease"] = false.into();
        value["assets"][0]["browser_download_url"] =
            "https://github.com/other/project/file.tar.gz".into();
        assert!(parse_single_release(
            &serde_json::to_vec(&value).unwrap(),
            "2.26.0",
            Platform::Mac
        )
        .is_err());
    }

    #[test]
    fn curates_latest_current_and_two_most_recent_rollback_versions() {
        let list = serde_json::json!([
            release("v2.26.21", "Windows-x64.zip"),
            release("v2.26.26", "Windows-x64.zip"),
            release("v2.26.24", "Windows-x64.zip"),
            release("v2.26.25", "Windows-x64.zip"),
            release("v2.26.22", "Windows-x64.zip"),
            release("v2.26.23", "Windows-x64.zip"),
            release("v2.26.25", "Windows-x64.zip") // duplicate tag must be deduped
        ]);
        let check = parse_releases(
            &serde_json::to_vec(&list).unwrap(),
            "2.26.25",
            Platform::WindowsX64,
        )
        .unwrap();
        assert_eq!(
            check.latest_upgrade.as_ref().map(|o| o.version.as_str()),
            Some("2.26.26")
        );
        let versions: Vec<&str> = check.offers.iter().map(|o| o.version.as_str()).collect();
        assert_eq!(versions, vec!["2.26.26", "2.26.25", "2.26.24", "2.26.23"]);

        let options = build_release_options(&check.offers, "2.26.25");
        assert_eq!(options.len(), 4);
        assert!(options[0].is_latest && !options[0].is_current && !options[0].is_downgrade);
        assert!(!options[1].is_latest && options[1].is_current && !options[1].is_downgrade);
        assert!(!options[2].is_latest && !options[2].is_current && options[2].is_downgrade);
        assert!(!options[3].is_latest && !options[3].is_current && options[3].is_downgrade);
    }

    #[test]
    fn current_latest_never_nags_but_still_exposes_two_previous_versions() {
        let mut missing_digest = release("v2.26.22", "Windows-x64.zip");
        missing_digest["assets"][0]["digest"] = serde_json::Value::Null;
        let list = serde_json::json!([
            release_with_notes("v2.26.25", "Windows-x64.zip", "Current notes"),
            release_with_notes("v2.26.24", "Windows-x64.zip", "Rollback 1 notes"),
            release_with_notes("v2.26.23", "Windows-x64.zip", "Rollback 2 notes"),
            missing_digest,
            release("v2.26.21", "Windows-x64.zip")
        ]);
        let check = parse_releases(
            &serde_json::to_vec(&list).unwrap(),
            "2.26.25",
            Platform::WindowsX64,
        )
        .unwrap();
        assert!(check.latest_upgrade.is_none());
        let versions: Vec<&str> = check.offers.iter().map(|o| o.version.as_str()).collect();
        assert_eq!(versions, vec!["2.26.25", "2.26.24", "2.26.23"]);

        let mut controller = Controller::default();
        controller.status.current_version = "2.26.25".into();
        controller.handle(Event::Checked(Ok(check)));
        assert_eq!(controller.status.phase, "current");
        assert!(controller.status.version.is_none());
        assert_eq!(controller.status.selected_version.as_deref(), Some("2.26.25"));
        assert_eq!(controller.status.notes, "Current notes");
        assert_eq!(controller.status.available_versions.len(), 3);
        assert!(controller.status.available_versions[0].is_latest);
        assert!(controller.status.available_versions[0].is_current);
        assert!(controller.status.available_versions[1].is_downgrade);
        assert!(controller.status.available_versions[2].is_downgrade);
    }

    #[test]
    fn controller_select_version_switches_cleanly_and_clears_stale_staged() {
        let list = serde_json::json!([
            release_with_notes("v2.26.26", "Windows-x64.zip", "Upgrade notes"),
            release_with_notes("v2.26.25", "Windows-x64.zip", "Current notes"),
            release_with_notes("v2.26.24", "Windows-x64.zip", "Rollback 1 notes"),
            release_with_notes("v2.26.23", "Windows-x64.zip", "Rollback 2 notes")
        ]);
        let check = parse_releases(
            &serde_json::to_vec(&list).unwrap(),
            "2.26.25",
            Platform::WindowsX64,
        )
        .unwrap();

        let mut controller = Controller::default();
        controller.status.current_version = "2.26.25".into();
        assert_eq!(controller.status.phase, "idle");
        assert!(!controller.busy);
        assert!(controller.staged.is_none());

        let checked_evt = Event::Checked(Ok(check));
        controller.handle(checked_evt.clone());
        assert_eq!(controller.status.phase, "available");
        assert_eq!(controller.status.version.as_deref(), Some("2.26.26"));
        assert_eq!(controller.status.selected_version.as_deref(), Some("2.26.26"));

        controller.handle(Event::Progress(42));
        assert_eq!(controller.status.progress, 42);

        let staged = Staged {
            directory: PathBuf::from("dummy"),
            version: "2.26.26".into(),
            digest: "a".repeat(64),
        };
        controller.handle(Event::Downloaded(Ok(staged)));
        assert_eq!(controller.status.phase, "ready");
        assert_eq!(controller.status.progress, 100);
        assert!(controller.staged.is_some());

        // Switching to rollback version clears stale staged for 2.26.26 and transitions to available.
        assert!(controller.select_version("2.26.24"));
        assert_eq!(controller.status.phase, "available");
        assert_eq!(controller.status.version.as_deref(), Some("2.26.24"));
        assert_eq!(controller.status.selected_version.as_deref(), Some("2.26.24"));
        assert_eq!(controller.status.notes, "Rollback 1 notes");
        assert!(controller.staged.is_none());

        // Switching to current version transitions cleanly back to current phase.
        assert!(controller.select_version("2.26.25"));
        assert_eq!(controller.status.phase, "current");
        assert!(controller.status.version.is_none());
        assert_eq!(controller.status.selected_version.as_deref(), Some("2.26.25"));
        assert_eq!(controller.status.notes, "Current notes");

        // Unknown version returns false and leaves state untouched.
        assert!(!controller.select_version("9.9.9"));
        assert_eq!(controller.status.phase, "current");
    }
}
