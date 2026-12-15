use chrono::{DateTime, Utc};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use uuid::Uuid;

use crate::data::default_local_data_folder;
use crate::models::AppVersionInfo;
use crate::services::log::{log_info, log_warn};

#[derive(Debug, Clone)]
pub struct GitHubReleaseAssetInfo {
    pub name: String,
    pub download_url: String,
    pub size_bytes: u64,
    pub content_type: String,
    pub api_url: String,
}

#[derive(Debug, Clone)]
pub struct UpdateCheckResult {
    pub success: bool,
    pub update_available: bool,
    pub current_version: String,
    pub latest_version: String,
    pub tag_name: String,
    pub release_title: String,
    pub release_notes: String,
    pub html_url: String,
    pub published_at: Option<DateTime<Utc>>,
    pub msi_asset: Option<GitHubReleaseAssetInfo>,
    pub portable_zip_asset: Option<GitHubReleaseAssetInfo>,
    pub deb_asset: Option<GitHubReleaseAssetInfo>,
    pub linux_tar_asset: Option<GitHubReleaseAssetInfo>,
    pub message: String,
}

#[derive(Debug, Clone)]
pub struct LocalGitSyncResult {
    pub success: bool,
    pub is_git_repo: bool,
    pub repo_root: String,
    pub branch: String,
    pub commits_behind: i32,
    pub latest_remote_tag: String,
    pub summary: String,
}

/// Cross-platform GitHub Releases (public & private repos) + Local Git updater
/// supporting Windows 11 (.msi / .zip with UAC elevation) and Linux Debian (.deb / .tar.gz).
pub struct GitUpdateService;

impl GitUpdateService {
    pub fn try_parse_version(raw: &str) -> Option<(u32, u32, u32, u32)> {
        let mut cleaned = raw.trim();
        if cleaned.is_empty() {
            return None;
        }
        if let Some(rest) = cleaned.strip_prefix('v').or_else(|| cleaned.strip_prefix('V')) {
            cleaned = rest;
        }
        if let Some((before_dash, _)) = cleaned.split_once('-') {
            cleaned = before_dash;
        }
        let parts: Vec<&str> = cleaned.split('.').filter(|s| !s.is_empty()).collect();
        if parts.len() < 2 || parts.len() > 4 {
            return None;
        }
        let mut nums = [0u32; 4];
        for (i, p) in parts.iter().enumerate() {
            nums[i] = p.parse::<u32>().ok()?;
        }
        Some((nums[0], nums[1], nums[2], nums[3]))
    }

    pub fn is_newer_version(current: &str, candidate: &str) -> bool {
        match (
            Self::try_parse_version(current),
            Self::try_parse_version(candidate),
        ) {
            (Some(cur), Some(cand)) => cand > cur,
            _ => false,
        }
    }

    pub fn resolve_effective_token(configured_token: Option<&str>) -> Option<String> {
        if let Some(t) = configured_token.map(str::trim).filter(|s| !s.is_empty()) {
            return Some(t.to_string());
        }
        if let Ok(env_t) = std::env::var("GITHUB_TOKEN").or_else(|_| std::env::var("GH_TOKEN")) {
            let trimmed = env_t.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_string());
            }
        }
        if let Ok(out) = Command::new("gh").args(["auth", "token"]).output() {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }

    pub fn check_for_github_update(
        repository: &str,
        configured_token: Option<&str>,
        current_version_override: Option<&str>,
    ) -> UpdateCheckResult {
        let current_version = current_version_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(AppVersionInfo::VERSION);
        let repo = normalize_repo_slug(repository);
        if repo.is_empty() {
            return failed_check(
                current_version,
                "Repository must be in 'owner/repo' format (e.g. yadielglz/radioappwin).",
            );
        }

        let token = Self::resolve_effective_token(configured_token);
        let client = match reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(20))
            .user_agent(format!("RadioAppStudio/{}", AppVersionInfo::VERSION))
            .build()
        {
            Ok(c) => c,
            Err(e) => return failed_check(current_version, &format!("HTTP client error: {e}")),
        };

        let api_url = format!("https://api.github.com/repos/{repo}/releases?per_page=15");
        let mut req = client
            .get(&api_url)
            .header("Accept", "application/vnd.github+json")
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(ref t) = token {
            req = req.header("Authorization", format!("Bearer {t}"));
        }

        let resp = match req.send() {
            Ok(r) => r,
            Err(e) => {
                log_warn("Updater", &format!("GitHub update check failed: {e}"));
                return failed_check(current_version, &format!("Could not reach GitHub: {e}"));
            }
        };

        let status = resp.status().as_u16();
        if !resp.status().is_success() {
            if status == 404 && token.is_none() {
                return failed_check(
                    current_version,
                    "GitHub returned 404 (Private repo). Enter a read-only GitHub Personal Access Token (Contents: Read), or sign in with 'gh auth login'.",
                );
            }
            if status == 401 || status == 403 {
                return failed_check(
                    current_version,
                    &format!("GitHub authentication failed (HTTP {status}). Check that your GitHub Token has 'Contents: Read-only' permission for {repo}."),
                );
            }
            return failed_check(current_version, &format!("GitHub API returned HTTP {status}."));
        }

        match resp.text() {
            Ok(json) => Self::parse_releases_json(&json, current_version),
            Err(e) => failed_check(current_version, &format!("Failed reading GitHub response: {e}")),
        }
    }

    pub fn parse_releases_json(releases_json: &str, current_version: &str) -> UpdateCheckResult {
        let Ok(val) = serde_json::from_str::<serde_json::Value>(releases_json) else {
            return failed_check(current_version, "Invalid GitHub Releases JSON.");
        };
        let Some(arr) = val.as_array() else {
            return failed_check(current_version, "Unexpected GitHub Releases response.");
        };

        let mut best_release: Option<UpdateCheckResult> = None;
        let mut best_ver: Option<(u32, u32, u32, u32)> = None;

        for rel in arr {
            if rel.get("draft").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let tag = rel
                .get("tag_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if tag.to_ascii_lowercase().contains("win7") {
                continue;
            }
            let Some(parsed_ver) = Self::try_parse_version(&tag) else {
                continue;
            };

            let mut assets = Vec::new();
            if let Some(asset_arr) = rel.get("assets").and_then(|v| v.as_array()) {
                for a in asset_arr {
                    let name = a.get("name").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let url = a
                        .get("browser_download_url")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    let api_url = a.get("url").and_then(|v| v.as_str()).unwrap_or("").to_string();
                    let size = a.get("size").and_then(|v| v.as_u64()).unwrap_or(0);
                    let ctype = a
                        .get("content_type")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_string();
                    if !name.is_empty() && (!url.is_empty() || !api_url.is_empty()) {
                        assets.push(GitHubReleaseAssetInfo {
                            name,
                            download_url: url,
                            size_bytes: size,
                            content_type: ctype,
                            api_url,
                        });
                    }
                }
            }

            let msi = assets
                .iter()
                .find(|a| {
                    a.name.to_ascii_lowercase().ends_with(".msi")
                        && !a.name.to_ascii_lowercase().contains("windows7")
                })
                .cloned();
            let zip = assets
                .iter()
                .find(|a| {
                    a.name.to_ascii_lowercase().ends_with(".zip")
                        && !a.name.to_ascii_lowercase().contains("windows7")
                })
                .cloned();
            let deb = assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".deb"))
                .cloned();
            let tar = assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase().ends_with(".tar.gz"))
                .cloned();

            if best_ver.map(|bv| parsed_ver > bv).unwrap_or(true) {
                best_ver = Some(parsed_ver);
                let title = rel
                    .get("name")
                    .and_then(|v| v.as_str())
                    .unwrap_or(&tag)
                    .to_string();
                let body = rel
                    .get("body")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let html_url = rel
                    .get("html_url")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let published_at = rel
                    .get("published_at")
                    .and_then(|v| v.as_str())
                    .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                    .map(|d| d.with_timezone(&Utc));

                let clean_ver = tag.trim_start_matches(['v', 'V']).to_string();
                let is_newer = Self::is_newer_version(current_version, &clean_ver);
                let message = if is_newer {
                    format!("Update available: v{clean_ver} (current: v{current_version})")
                } else {
                    format!("You are up to date (v{current_version}; latest on GitHub: v{clean_ver}).")
                };

                best_release = Some(UpdateCheckResult {
                    success: true,
                    update_available: is_newer,
                    current_version: current_version.to_string(),
                    latest_version: clean_ver,
                    tag_name: tag,
                    release_title: title,
                    release_notes: body,
                    html_url,
                    published_at,
                    msi_asset: msi,
                    portable_zip_asset: zip,
                    deb_asset: deb,
                    linux_tar_asset: tar,
                    message,
                });
            }
        }

        best_release.unwrap_or_else(|| {
            failed_check(current_version, "No compatible releases found on GitHub yet.")
        })
    }

    pub fn download_asset(
        asset: &GitHubReleaseAssetInfo,
        configured_token: Option<&str>,
    ) -> Result<PathBuf, String> {
        let updates_dir = default_local_data_folder().join("updates");
        let _ = fs::create_dir_all(&updates_dir);
        let safe_name = Path::new(&asset.name)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("update.bin");
        let dest_path = updates_dir.join(safe_name);
        let temp_path = updates_dir.join(format!("{safe_name}.downloading"));

        let token = Self::resolve_effective_token(configured_token);
        let use_private_api = token.is_some() && !asset.api_url.trim().is_empty();
        let target_url = if use_private_api {
            &asset.api_url
        } else {
            &asset.download_url
        };

        let client = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(600))
            .user_agent(format!("RadioAppStudio/{}", AppVersionInfo::VERSION))
            .build()
            .map_err(|e| format!("HTTP client error: {e}"))?;

        let mut req = client.get(target_url);
        if use_private_api {
            req = req
                .header("Accept", "application/octet-stream")
                .header("Authorization", format!("Bearer {}", token.unwrap()));
        }

        let mut resp = req
            .send()
            .map_err(|e| format!("Download request failed: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("Download returned HTTP {}", resp.status().as_u16()));
        }

        let mut out_file =
            File::create(&temp_path).map_err(|e| format!("Failed creating temp file: {e}"))?;
        std::io::copy(&mut resp, &mut out_file)
            .map_err(|e| format!("Download copy failed: {e}"))?;
        out_file
            .flush()
            .map_err(|e| format!("Failed flushing download: {e}"))?;
        drop(out_file);

        if dest_path.exists() {
            let _ = fs::remove_file(&dest_path);
        }
        fs::rename(&temp_path, &dest_path)
            .map_err(|e| format!("Failed finalizing download: {e}"))?;

        if let Err(err) = Self::validate_downloaded_package(&dest_path) {
            let _ = fs::remove_file(&dest_path);
            return Err(format!("Downloaded update file '{safe_name}' is invalid: {err}"));
        }

        log_info(
            "Updater",
            &format!("Downloaded and verified release asset to '{}'", dest_path.display()),
        );
        Ok(dest_path)
    }

    /// Validates magic headers for `.msi` (OLE), `.zip` (PK), `.deb` (`!<arch>\n`), and `.tar.gz` (GZIP).
    pub fn validate_downloaded_package(file_path: &Path) -> Result<(), String> {
        let meta = fs::metadata(file_path).map_err(|_| "File does not exist.".to_string())?;
        if meta.len() < 4096 {
            return Err(format!(
                "File is unexpectedly small ({} bytes) — download may have been blocked or truncated.",
                meta.len()
            ));
        }

        let mut header = [0u8; 8];
        let mut f = File::open(file_path).map_err(|e| format!("Could not read file header: {e}"))?;
        let n = f
            .read(&mut header)
            .map_err(|e| format!("Could not read file header: {e}"))?;
        if n < 4 {
            return Err("Could not read file header.".to_string());
        }

        let name_lower = file_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        if name_lower.ends_with(".msi") {
            let ole_magic = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
            if header != ole_magic {
                return Err(
                    "File is not a valid Windows Installer (.msi) package (possible GitHub auth/redirect page)."
                        .to_string(),
                );
            }
        } else if name_lower.ends_with(".zip") {
            if &header[0..4] != b"PK\x03\x04" {
                return Err("File is not a valid ZIP archive.".to_string());
            }
        } else if name_lower.ends_with(".deb") {
            if &header[0..8] != b"!<arch>\n" {
                return Err("File is not a valid Debian (.deb) package.".to_string());
            }
        } else if name_lower.ends_with(".tar.gz") && (header[0] != 0x1F || header[1] != 0x8B) {
            return Err("File is not a valid GZIP tarball (.tar.gz).".to_string());
        }

        Ok(())
    }

    pub fn build_msi_updater_script(
        downloaded_msi_path: &str,
        current_pid: u32,
        app_install_dir: &str,
        log_dir: &str,
    ) -> String {
        let esc = |s: &str| s.replace('\'', "''");
        let safe_msi = esc(downloaded_msi_path);
        let safe_exe = esc(&format!(
            "{}\\radioapp-studio.exe",
            app_install_dir.trim_end_matches(['\\', '/'])
        ));
        let safe_log_dir = esc(log_dir);
        let msi_log = esc(&format!(
            "{}\\last-msi-install.log",
            log_dir.trim_end_matches(['\\', '/'])
        ));
        let run_log = esc(&format!(
            "{}\\last-update.log",
            log_dir.trim_end_matches(['\\', '/'])
        ));

        format!(
            r#"
$ErrorActionPreference = 'Continue'
New-Item -ItemType Directory -Path '{safe_log_dir}' -Force | Out-Null
$log = '{run_log}'
function Write-Log([string]$msg) {{
    $ts = (Get-Date).ToString('yyyy-MM-dd HH:mm:ss')
    Add-Content -LiteralPath $log -Value "[$ts] $msg" -Encoding UTF8
}}

Write-Log '=== Starting RadioApp Studio MSI Update ==='
Write-Log 'MSI: {safe_msi}'
try {{ Wait-Process -Id {current_pid} -Timeout 25 -ErrorAction SilentlyContinue }} catch {{}}
Start-Sleep -Milliseconds 1200

$msiArgs = '/i "{safe_msi}" /qb! /norestart /l*v "{msi_log}"'
Write-Log "Launching elevated msiexec.exe $msiArgs"

$exitCode = -1
try {{
    $proc = Start-Process -FilePath 'msiexec.exe' -ArgumentList $msiArgs -Verb RunAs -PassThru -Wait
    $exitCode = $proc.ExitCode
    Write-Log "msiexec exited with code $exitCode"
}} catch {{
    Write-Log "msiexec launch failed: $($_.Exception.Message)"
    $exitCode = 1223
}}

$programFilesExe = Join-Path $env:ProgramFiles 'RadioAppStudio\radioapp-studio.exe'
$relaunchExe = if (Test-Path $programFilesExe) {{ $programFilesExe }} elseif (Test-Path '{safe_exe}') {{ '{safe_exe}' }} else {{ '' }}

if ($exitCode -eq 0 -or $exitCode -eq 3010) {{
    Write-Log "MSI upgrade succeeded (code $exitCode). Relaunching: $relaunchExe"
    if ($relaunchExe) {{
        Start-Process -FilePath $relaunchExe -WorkingDirectory (Split-Path $relaunchExe)
    }}
}} else {{
    Write-Log "MSI upgrade did NOT complete (exit code $exitCode). See {msi_log}"
    if ($relaunchExe) {{
        Start-Process -FilePath $relaunchExe -WorkingDirectory (Split-Path $relaunchExe)
    }}
}}

try {{ Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue }} catch {{}}
"#
        )
    }

    pub fn build_zip_updater_script(
        downloaded_zip_path: &str,
        current_pid: u32,
        app_install_dir: &str,
        log_dir: &str,
    ) -> String {
        let esc = |s: &str| s.replace('\'', "''");
        let safe_zip = esc(downloaded_zip_path);
        let safe_dir = esc(app_install_dir.trim_end_matches(['\\', '/']));
        let safe_exe = esc(&format!(
            "{}\\radioapp-studio.exe",
            app_install_dir.trim_end_matches(['\\', '/'])
        ));
        let safe_log_dir = esc(log_dir);
        let run_log = esc(&format!(
            "{}\\last-update.log",
            log_dir.trim_end_matches(['\\', '/'])
        ));
        let stage_dir = esc(&std::env::temp_dir()
            .join(format!("radioapp-stage-{}", Uuid::new_v4().simple()))
            .display()
            .to_string());

        format!(
            r#"
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Path '{safe_log_dir}' -Force | Out-Null
$log = '{run_log}'
function Write-Log([string]$msg) {{
    $ts = (Get-Date).ToString('yyyy-MM-dd HH:mm:ss')
    Add-Content -LiteralPath $log -Value "[$ts] $msg" -Encoding UTF8
}}

Write-Log '=== Starting RadioApp Studio Portable ZIP Update ==='
try {{ Wait-Process -Id {current_pid} -Timeout 25 -ErrorAction SilentlyContinue }} catch {{}}
Start-Sleep -Milliseconds 1000

$stage = '{stage_dir}'
$dest = '{safe_dir}'
try {{
    New-Item -ItemType Directory -Path $stage -Force | Out-Null
    Expand-Archive -LiteralPath '{safe_zip}' -DestinationPath $stage -Force
    $needsElevation = $false
    try {{
        $probe = Join-Path $dest '.radioapp-write-test'
        [System.IO.File]::WriteAllText($probe, 'ok')
        Remove-Item -LiteralPath $probe -Force -ErrorAction SilentlyContinue
    }} catch {{
        $needsElevation = $true
    }}
    if ($needsElevation) {{
        $copyCmd = "Copy-Item -Path '$stage\*' -Destination '$dest' -Recurse -Force"
        $p = Start-Process -FilePath 'powershell.exe' -ArgumentList '-NoProfile','-ExecutionPolicy','Bypass','-Command',$copyCmd -Verb RunAs -PassThru -Wait
        if ($p.ExitCode -ne 0) {{ throw "Elevated copy exited with code $($p.ExitCode)" }}
    }} else {{
        Copy-Item -Path (Join-Path $stage '*') -Destination $dest -Recurse -Force
    }}
    Write-Log 'Portable ZIP update applied successfully.'
}} finally {{
    try {{ if (Test-Path $stage) {{ Remove-Item -LiteralPath $stage -Recurse -Force -ErrorAction SilentlyContinue }} }} catch {{}}
}}

if (Test-Path '{safe_exe}') {{
    Start-Process -FilePath '{safe_exe}' -WorkingDirectory '{safe_dir}'
}}
try {{ Remove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue }} catch {{}}
"#
        )
    }

    pub fn build_deb_updater_script(
        downloaded_deb_path: &str,
        current_pid: u32,
        log_dir: &str,
    ) -> String {
        format!(
            r#"#!/usr/bin/env bash
set -euo pipefail
mkdir -p "{log_dir}"
LOG="{log_dir}/last-update.log"
echo "[$(date)] Starting Debian .deb update: {downloaded_deb_path}" >> "$LOG"
for _ in $(seq 1 50); do
  kill -0 {current_pid} 2>/dev/null || break
  sleep 0.2
done
if command -v pkexec >/dev/null 2>&1; then
  pkexec dpkg -i "{downloaded_deb_path}" >> "$LOG" 2>&1 || true
else
  sudo dpkg -i "{downloaded_deb_path}" >> "$LOG" 2>&1 || true
fi
nohup /usr/bin/radioapp-studio >/dev/null 2>&1 &
rm -f "$0"
"#
        )
    }

    pub fn launch_downloaded_update(
        downloaded_file: &Path,
        current_pid: u32,
        app_install_dir: &Path,
    ) -> Result<(), String> {
        Self::validate_downloaded_package(downloaded_file)?;
        let log_dir = default_local_data_folder().join("updates");
        let _ = fs::create_dir_all(&log_dir);
        let name_lower = downloaded_file
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();

        #[cfg(windows)]
        {
            let script_content = if name_lower.ends_with(".msi") {
                Self::build_msi_updater_script(
                    &downloaded_file.display().to_string(),
                    current_pid,
                    &app_install_dir.display().to_string(),
                    &log_dir.display().to_string(),
                )
            } else if name_lower.ends_with(".zip") {
                Self::build_zip_updater_script(
                    &downloaded_file.display().to_string(),
                    current_pid,
                    &app_install_dir.display().to_string(),
                    &log_dir.display().to_string(),
                )
            } else {
                return Err("Unsupported Windows update package extension.".to_string());
            };
            let script_path =
                std::env::temp_dir().join(format!("radioapp-update-{}.ps1", Uuid::new_v4().simple()));
            fs::write(&script_path, script_content)
                .map_err(|e| format!("Failed writing updater script: {e}"))?;
            Command::new("powershell.exe")
                .args([
                    "-NoProfile",
                    "-ExecutionPolicy",
                    "Bypass",
                    "-WindowStyle",
                    "Minimized",
                    "-File",
                    &script_path.display().to_string(),
                ])
                .spawn()
                .map_err(|e| format!("Failed spawning PowerShell updater: {e}"))?;
            Ok(())
        }

        #[cfg(not(windows))]
        {
            let _ = app_install_dir;
            if !name_lower.ends_with(".deb") {
                return Err("On Debian Linux, automatic install supports .deb packages.".to_string());
            }
            let script = Self::build_deb_updater_script(
                &downloaded_file.display().to_string(),
                current_pid,
                &log_dir.display().to_string(),
            );
            let script_path =
                std::env::temp_dir().join(format!("radioapp-deb-update-{}.sh", Uuid::new_v4().simple()));
            fs::write(&script_path, script)
                .map_err(|e| format!("Failed writing Debian updater script: {e}"))?;
            Command::new("bash")
                .arg(&script_path)
                .spawn()
                .map_err(|e| format!("Failed launching Debian updater: {e}"))?;
            Ok(())
        }
    }

    pub fn find_git_root(start_path: &Path) -> Option<PathBuf> {
        let mut current = if start_path.is_file() {
            start_path.parent()?.to_path_buf()
        } else {
            start_path.to_path_buf()
        };
        loop {
            if current.join(".git").exists() {
                return Some(current);
            }
            if !current.pop() {
                return None;
            }
        }
    }

    pub fn fetch_from_local_git(configured_repo_path: Option<&str>) -> LocalGitSyncResult {
        let root = configured_repo_path
            .filter(|s| !s.trim().is_empty())
            .and_then(|s| Self::find_git_root(Path::new(s)))
            .or_else(|| {
                std::env::current_exe()
                    .ok()
                    .and_then(|p| Self::find_git_root(&p))
            });
        let Some(root) = root else {
            return LocalGitSyncResult {
                success: false,
                is_git_repo: false,
                repo_root: String::new(),
                branch: String::new(),
                commits_behind: 0,
                latest_remote_tag: String::new(),
                summary: "No local .git checkout found. Use GitHub Releases Update above."
                    .to_string(),
            };
        };

        let root_str = root.display().to_string();
        let (code, _, stderr) = run_git(&root, &["fetch", "--all", "--tags", "--prune"]);
        if code != 0 {
            return LocalGitSyncResult {
                success: false,
                is_git_repo: true,
                repo_root: root_str,
                branch: String::new(),
                commits_behind: 0,
                latest_remote_tag: String::new(),
                summary: format!("git fetch failed: {}", stderr.trim()),
            };
        }

        let (_, branch_out, _) = run_git(&root, &["rev-parse", "--abbrev-ref", "HEAD"]);
        let (_, behind_out, _) = run_git(&root, &["rev-list", "--count", "HEAD..@{u}"]);
        let (tag_code, tag_out, _) =
            run_git(&root, &["describe", "--tags", "--abbrev=0", "origin/main"]);

        let branch = branch_out.trim().to_string();
        let behind = behind_out.trim().parse::<i32>().unwrap_or(0);
        let tag = if tag_code == 0 {
            tag_out.trim().to_string()
        } else {
            String::new()
        };
        let tag_suffix = if tag.is_empty() {
            ".".to_string()
        } else {
            format!(" (latest tag: {tag}).")
        };
        let summary = if behind > 0 {
            format!("Git fetched '{branch}': {behind} new commit(s) available{tag_suffix}")
        } else {
            format!("Git '{branch}' is up to date{tag_suffix}")
        };

        LocalGitSyncResult {
            success: true,
            is_git_repo: true,
            repo_root: root_str,
            branch,
            commits_behind: behind,
            latest_remote_tag: tag,
            summary,
        }
    }
}

fn run_git(cwd: &Path, args: &[&str]) -> (i32, String, String) {
    match Command::new("git").args(args).current_dir(cwd).output() {
        Ok(o) => (
            o.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&o.stdout).to_string(),
            String::from_utf8_lossy(&o.stderr).to_string(),
        ),
        Err(e) => (-1, String::new(), e.to_string()),
    }
}

fn normalize_repo_slug(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(rest) = s.strip_prefix("https://github.com/") {
        s = rest;
    }
    if let Some(rest) = s.strip_suffix(".git") {
        s = rest;
    }
    s = s.trim_matches('/');
    let parts: Vec<&str> = s.split('/').collect();
    if parts.len() == 2 && !parts[0].trim().is_empty() && !parts[1].trim().is_empty() {
        format!("{}/{}", parts[0].trim(), parts[1].trim())
    } else {
        String::new()
    }
}

fn failed_check(current_version: &str, message: &str) -> UpdateCheckResult {
    UpdateCheckResult {
        success: false,
        update_available: false,
        current_version: current_version.to_string(),
        latest_version: current_version.to_string(),
        tag_name: String::new(),
        release_title: String::new(),
        release_notes: String::new(),
        html_url: String::new(),
        published_at: None,
        msi_asset: None,
        portable_zip_asset: None,
        deb_asset: None,
        linux_tar_asset: None,
        message: message.to_string(),
    }
}
