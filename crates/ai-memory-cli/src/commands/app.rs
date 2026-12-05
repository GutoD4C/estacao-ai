//! Local launcher (`estacao-ai app`) that ensures the background server is
//! running and opens Estação I.A as a normal tab in the default web browser.
//!
//! Zero-command turnkey experience for `.deb`, `.AppImage`, and Windows 10 & 11
//! `.exe`:
//! 1. On Windows, if launched from outside `%LOCALAPPDATA%\Programs\estacao-ai`
//!    (e.g. double-clicked directly from `Downloads`), self-installs the
//!    binary and creates Desktop & Start Menu shortcuts (`Estação-ai.lnk`).
//! 2. On first launch on any OS, automatically runs `estacao-ai setup --yes`
//!    to initialize the database, wiki, MCP servers, hooks, skills, and the
//!    per-user background service without requiring any terminal commands.
//! 3. Ensures the local server (`serve --transport http --enable-web`) is
//!    running and opens `http://127.0.0.1:49374/web/chat` as a normal browser
//!    tab (never in isolated `--app` window mode and without touching or
//!    minimizing other browser windows).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::Duration;

use anyhow::Result;

use crate::cli::{AppArgs, Command as CliCommand};
use crate::config::Config;

const AUTO_SETUP_MARKER: &str = ".auto-setup-v1";

pub async fn run(config: &Config, args: AppArgs, _config_path: Option<&Path>) -> Result<()> {
    let _ = std::fs::create_dir_all(&config.data_dir);

    #[cfg(windows)]
    let exe_path = ensure_windows_self_install();
    #[cfg(not(windows))]
    let exe_path = {
        let current = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("estacao-ai"));
        if let Some(home) = dirs::home_dir() {
            ai_memory_web::remover_binarios_sombra_usuario(&current, &home, None);
        } else if let Some(dir) = current.parent() {
            ai_memory_web::limpar_residuos_versoes_antigas_no_diretorio(dir, Some(&current));
        }
        current
    };

    ensure_first_run_setup(&exe_path, &config.data_dir);

    let base_url = crate::http_client::display_url(&config.server_url)
        .trim_end_matches('/')
        .to_owned();
    let base_url = if base_url.is_empty() {
        "http://127.0.0.1:49374".to_owned()
    } else {
        base_url
    };
    let page = args
        .page
        .as_deref()
        .unwrap_or("chat")
        .trim_start_matches('/');
    let app_url = format!("{base_url}/web/{page}");
    let health_url = format!("{base_url}/healthz");

    let client = reqwest::Client::builder()
        .timeout(Duration::from_millis(1200))
        .no_proxy()
        .build()?;

    let current_version = env!("CARGO_PKG_VERSION");
    if let Some(running_version) = probe_running_server_version(&client, &health_url).await {
        if running_version.as_deref() == Some(current_version) || !is_local_url(&base_url) {
            if !args.no_open {
                open_desktop_window(&app_url, &config.data_dir);
            }
            println!("Estação-ai ativa em: {app_url}");
            return Ok(());
        }

        // Uma versão antiga da Estação I.A ainda está respondendo na porta local.
        // Substitui apenas o processo servidor da Estação I.A (sem afetar terminais)
        // para garantir que a aplicação já reinicialize na nova versão.
        if restart_or_stop_stale_local_server(&client, &health_url, &exe_path, &config.data_dir)
            .await
        {
            if !args.no_open {
                open_desktop_window(&app_url, &config.data_dir);
            }
            println!("Estação-ai ativa em: {app_url}");
            return Ok(());
        }
    }

    if !args.no_open && start_windows_service_host(&exe_path, &config.data_dir) {
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if client
                .get(&health_url)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                open_desktop_window(&app_url, &config.data_dir);
                println!("Estação-ai ativa em: {app_url}");
                return Ok(());
            }
        }
    }

    let poll_client = client.clone();
    let poll_health = health_url.clone();
    let launch_url = app_url.clone();
    let data_dir = config.data_dir.clone();
    let no_open = args.no_open;
    tokio::spawn(async move {
        for _ in 0..60 {
            tokio::time::sleep(Duration::from_millis(250)).await;
            if poll_client
                .get(&poll_health)
                .send()
                .await
                .is_ok_and(|r| r.status().is_success())
            {
                if !no_open {
                    open_desktop_window(&launch_url, &data_dir);
                }
                break;
            }
        }
    });

    let parsed =
        crate::cli::try_parse_from(["estacao-ai", "serve", "--transport", "http", "--enable-web"])
            .map_err(|e| anyhow::anyhow!(e.to_string()))?;

    if let CliCommand::Serve(serve_args) = parsed.command {
        super::serve::run(config, serve_args).await
    } else {
        Ok(())
    }
}

fn is_local_url(url: &str) -> bool {
    reqwest::Url::parse(url).is_ok_and(|parsed| {
        matches!(parsed.scheme(), "http" | "https")
            && matches!(parsed.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
    })
}

async fn probe_running_server_version(
    client: &reqwest::Client,
    health_url: &str,
) -> Option<Option<String>> {
    let resp = client.get(health_url).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let body = resp.json::<serde_json::Value>().await.ok();
    let version = body
        .as_ref()
        .and_then(|v| v.get("version"))
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_owned);
    Some(version)
}

#[cfg(any(target_os = "linux", test))]
fn is_estacao_executable_path(exe: &str, home: Option<&Path>) -> bool {
    let trimmed = exe.strip_suffix(" (deleted)").unwrap_or(exe);
    let path = Path::new(trimmed);
    let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    let is_estacao_name = matches!(file_name, "estacao-ai" | "ai-memory" | "estacao-ai-desktop")
        || file_name.starts_with("estacao-ai.")
        || file_name.starts_with("ai-memory.");
    if !is_estacao_name {
        return false;
    }

    if matches!(
        trimmed,
        "/usr/lib/estacao-ai/estacao-ai"
            | "/usr/bin/estacao-ai"
            | "/usr/local/lib/estacao-ai/estacao-ai"
            | "/usr/local/bin/estacao-ai"
            | "/usr/local/bin/ai-memory"
            | "/usr/local/bin/estacao-ai-desktop"
    ) || trimmed.starts_with("/usr/lib/estacao-ai/")
        || trimmed.starts_with("/usr/local/lib/estacao-ai/")
        || trimmed.starts_with("/usr/local/bin/")
    {
        return true;
    }

    if let Some(home) = home {
        let allowed_roots = [
            home.join(".local/bin"),
            home.join(".local/lib/estacao-ai"),
            home.join(".local/lib/ai-memory"),
            home.join(".cargo/bin"),
            home.join("bin"),
        ];
        if allowed_roots.iter().any(|root| path.starts_with(root)) {
            return true;
        }
    }

    false
}

#[cfg(any(target_os = "linux", test))]
fn cmdline_is_estacao_server(exe: &str, cmdline: &[u8]) -> bool {
    let trimmed = exe.strip_suffix(" (deleted)").unwrap_or(exe);
    if let Some(name) = Path::new(trimmed).file_name().and_then(|n| n.to_str())
        && (name == "estacao-ai-desktop" || name.starts_with("estacao-ai-desktop."))
    {
        return true;
    }
    cmdline
        .split(|&b| b == 0)
        .filter(|arg| !arg.is_empty())
        .any(|arg| matches!(arg, b"serve" | b"app" | b"tray" | b"service-host"))
}

#[cfg(target_os = "linux")]
fn stop_stale_linux_server_processes() {
    let self_pid = std::process::id();
    let home = dirs::home_dir();
    let Ok(entries) = std::fs::read_dir("/proc") else {
        return;
    };

    let mut targets = Vec::new();
    for entry in entries.flatten() {
        let Some(pid_str) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Ok(pid) = pid_str.parse::<u32>() else {
            continue;
        };
        if pid == self_pid {
            continue;
        }
        let proc_dir = entry.path();
        let Ok(exe_target) = std::fs::read_link(proc_dir.join("exe")) else {
            continue;
        };
        let exe_str = exe_target.to_string_lossy();
        if !is_estacao_executable_path(&exe_str, home.as_deref()) {
            continue;
        }
        let Ok(cmdline) = std::fs::read(proc_dir.join("cmdline")) else {
            continue;
        };
        if cmdline_is_estacao_server(&exe_str, &cmdline) {
            targets.push(pid);
        }
    }

    if targets.is_empty() {
        return;
    }

    for &pid in &targets {
        let _ = Command::new("kill")
            .args(["-TERM", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }

    for _ in 0..15 {
        targets.retain(|&pid| Path::new(&format!("/proc/{pid}")).exists());
        if targets.is_empty() {
            return;
        }
        std::thread::sleep(Duration::from_millis(200));
    }

    for &pid in &targets {
        let _ = Command::new("kill")
            .args(["-KILL", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    std::thread::sleep(Duration::from_millis(200));
}

#[cfg(target_os = "linux")]
fn try_restart_linux_user_service(exe_path: &Path) -> bool {
    let active = Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "estacao-ai.service"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !active {
        return false;
    }

    let exec_out = Command::new("systemctl")
        .args([
            "--user",
            "show",
            "-p",
            "ExecStart",
            "--value",
            "estacao-ai.service",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    let points_to_current = exec_out.is_ok_and(|out| {
        let stdout = String::from_utf8_lossy(&out.stdout);
        let curr_canon = std::fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
        stdout.split_whitespace().any(|tok| {
            let candidate = tok
                .strip_prefix("path=")
                .unwrap_or(tok)
                .trim_end_matches(';');
            let path = Path::new(candidate);
            path.is_absolute()
                && std::fs::canonicalize(path)
                    .map(|p| p == curr_canon)
                    .unwrap_or(false)
        })
    });

    if points_to_current {
        return Command::new("systemctl")
            .args(["--user", "restart", "estacao-ai.service"])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
    }

    let _ = Command::new("systemctl")
        .args(["--user", "stop", "estacao-ai.service"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
    false
}

/// Stops an older local Estação I.A server or restarts the user systemd service
/// onto the current binary. Returns `true` if the service was restarted and is
/// already serving the current version.
async fn restart_or_stop_stale_local_server(
    client: &reqwest::Client,
    health_url: &str,
    exe_path: &Path,
    data_dir: &Path,
) -> bool {
    #[cfg(target_os = "linux")]
    {
        let current_version = env!("CARGO_PKG_VERSION");
        if try_restart_linux_user_service(exe_path) {
            for _ in 0..24 {
                tokio::time::sleep(Duration::from_millis(250)).await;
                if probe_running_server_version(client, health_url)
                    .await
                    .flatten()
                    .as_deref()
                    == Some(current_version)
                {
                    return true;
                }
            }
        }
        stop_stale_linux_server_processes();
        let _ = data_dir;
    }

    #[cfg(windows)]
    {
        let _ = exe_path;
        parar_instancias_windows_antigas(data_dir);
    }

    #[cfg(not(any(target_os = "linux", windows)))]
    {
        let _ = (exe_path, data_dir);
    }

    for _ in 0..16 {
        if probe_running_server_version(client, health_url)
            .await
            .is_none()
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    false
}

fn canonical_exe_marker(exe_path: &Path) -> String {
    let resolved = std::fs::canonicalize(exe_path).unwrap_or_else(|_| exe_path.to_path_buf());
    resolved.to_string_lossy().into_owned()
}

fn needs_auto_setup(marker: &Path, exe_path: &Path) -> bool {
    let Ok(recorded) = std::fs::read_to_string(marker) else {
        return true;
    };
    recorded.trim() != canonical_exe_marker(exe_path)
}

/// Runs `estacao-ai setup --yes` on first launch — and automatically re-syncs
/// hooks/MCP/service if the installed executable path changed (e.g. migrating
/// from `~/.local/bin/estacao-ai` to `/usr/bin/estacao-ai`).
fn ensure_first_run_setup(exe_path: &Path, data_dir: &Path) {
    let marker = data_dir.join(AUTO_SETUP_MARKER);
    if !needs_auto_setup(&marker, exe_path) {
        return;
    }

    let mut cmd = Command::new(exe_path);
    cmd.args(["--data-dir"])
        .arg(data_dir)
        .args(["setup", "--yes"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let _ = cmd.status();

    let marker_body = format!("{}\n", canonical_exe_marker(exe_path));
    let _ = std::fs::write(&marker, marker_body);
}

#[cfg(windows)]
fn parar_instancias_windows_antigas(data_dir: &Path) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let stop_file = data_dir.join("service-host.stop");
    let state_file = data_dir.join("service-host.json");
    if state_file.exists() {
        let _ = std::fs::create_dir_all(data_dir);
        let _ = std::fs::write(&stop_file, b"upgrade");
        for _ in 0..40 {
            if !state_file.exists() {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    let pid_atual = std::process::id();
    let ps_kill = format!(
        "Get-Process | Where-Object {{ $_.Id -ne {pid_atual} -and ($_.Name -eq 'estacao-ai' -or $_.Name -eq 'estacao-ai-desktop' -or $_.Name -eq 'ai-memory') }} | Stop-Process -Force -ErrorAction SilentlyContinue"
    );
    let _ = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-Command",
            &ps_kill,
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .status();
}

#[cfg(windows)]
fn copiar_executavel_substituindo_antigo(origem: &Path, destino: &Path) -> bool {
    if std::fs::copy(origem, destino).is_ok() {
        return true;
    }
    let backup = destino.with_extension("old");
    if backup.exists() {
        let _ = std::fs::remove_file(&backup);
    }
    let moveu_antigo = destino.exists() && std::fs::rename(destino, &backup).is_ok();
    let copiou = std::fs::copy(origem, destino).is_ok();
    if !copiou && moveu_antigo {
        let _ = std::fs::rename(&backup, destino);
    } else if backup.exists() {
        let _ = std::fs::remove_file(&backup);
    }
    copiou
}

/// On Windows 10 & 11, if the user double-clicks the standalone `.exe` from
/// `Downloads` or Desktop, automatically installs it into
/// `%LOCALAPPDATA%\Programs\estacao-ai\estacao-ai.exe` and creates Desktop &
/// Start Menu shortcuts so no installer or terminal command is needed.
#[cfg(windows)]
fn ensure_windows_self_install() -> PathBuf {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;

    let current = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("estacao-ai.exe"));
    let Some(local_app_data) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) else {
        return current;
    };
    let install_dir = local_app_data.join("Programs").join("estacao-ai");
    let installed_exe = install_dir.join("estacao-ai.exe");
    let mut substituido = false;

    if current != installed_exe && std::fs::create_dir_all(&install_dir).is_ok() {
        parar_instancias_windows_antigas(&local_app_data.join("estacao-ai"));
        ai_memory_web::limpar_residuos_versoes_antigas_no_diretorio(&install_dir, None);
        substituido = copiar_executavel_substituindo_antigo(&current, &installed_exe);
    }

    let target_exe = if installed_exe.exists() {
        installed_exe
    } else {
        current
    };

    if let Some(home) = dirs::home_dir() {
        ai_memory_web::remover_binarios_sombra_usuario(&target_exe, &home, Some(&local_app_data));
    } else {
        ai_memory_web::limpar_residuos_versoes_antigas_no_diretorio(
            &install_dir,
            Some(&target_exe),
        );
    }
    ai_memory_web::limpar_arquivos_por_prefixo(
        &std::env::temp_dir(),
        "estacao-update-",
        ".exe",
        None,
    );

    let shortcut_marker = install_dir.join(".shortcuts-v1");
    if substituido || !shortcut_marker.exists() {
        let exe_str = target_exe.display().to_string().replace('\'', "''");
        let ps_script = format!(
            "$ws = New-Object -ComObject WScript.Shell; \
             foreach ($dir in @([Environment]::GetFolderPath('Desktop'), [Environment]::GetFolderPath('Programs'))) {{ \
               if ($dir -and (Test-Path $dir)) {{ \
                 foreach ($legacy in @('ai-memory.lnk', 'AI Memory.lnk')) {{ \
                   $oldLnk = Join-Path $dir $legacy; \
                   if (Test-Path $oldLnk) {{ Remove-Item -Force -ErrorAction SilentlyContinue $oldLnk }} \
                 }} \
                 $lnk = $ws.CreateShortcut((Join-Path $dir 'Estação-ai.lnk')); \
                 $lnk.TargetPath = '{exe_str}'; \
                 $lnk.Arguments = 'app'; \
                 $lnk.IconLocation = '{exe_str},0'; \
                 $lnk.Description = 'Abrir Estação I.A no navegador'; \
                 $lnk.Save(); \
               }} \
             }}"
        );
        let _ = Command::new("powershell")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &ps_script,
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .status();
        let _ = std::fs::write(&shortcut_marker, b"ok\n");
    }

    target_exe
}

fn build_desktop_target_url(url: &str, data_dir: &Path) -> String {
    // The desktop owner can enroll a signer. Only a digest is stored on disk.
    // The fragment stays in the browser and is never sent in an HTTP URL.
    let mut target = url.to_owned();
    if let Ok(mut local) = reqwest::Url::parse(url)
        && matches!(local.scheme(), "http" | "https")
        && matches!(local.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
    {
        use sha2::{Digest, Sha256};
        use std::io::Write;
        let ticket = uuid::Uuid::new_v4().to_string();
        let result = (|| -> std::io::Result<()> {
            let mut file = tempfile::NamedTempFile::new_in(data_dir)?;
            write!(file, "{:x}", Sha256::digest(ticket.as_bytes()))?;
            file.persist(data_dir.join(".nostr-desktop"))?;
            Ok(())
        })();
        if result.is_ok() {
            local.set_fragment(Some(&format!("estacao-vinculo={ticket}")));
            target = local.to_string();
        }
    }
    target
}

/// Opens the Estação I.A panel directly as a normal tab in the system's default
/// web browser (Google Chrome, Edge, Firefox, etc.), without isolated app-mode
/// windows or tray hooks that interfere with the browser.
pub fn open_desktop_window(url: &str, data_dir: &Path) {
    let target = build_desktop_target_url(url, data_dir);
    let url = target.as_str();

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = Command::new("cmd")
            .args(["/C", "start", "", url])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }

    #[cfg(target_os = "linux")]
    {
        let _ = Command::new("xdg-open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }

    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open")
            .arg(url)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

fn start_windows_service_host(exe_path: &Path, data_dir: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut cmd = Command::new(exe_path);
        cmd.arg("--data-dir").arg(data_dir);
        let config_file = data_dir.join("config.toml");
        if config_file.is_file() {
            cmd.arg("--config").arg(&config_file);
        }
        cmd.arg("service-host")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW);
        cmd.spawn().is_ok()
    }
    #[cfg(not(windows))]
    {
        let _ = (exe_path, data_dir);
        false
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::{
        build_desktop_target_url, canonical_exe_marker, cmdline_is_estacao_server,
        is_estacao_executable_path, is_local_url, needs_auto_setup,
    };

    #[test]
    fn estacao_executable_matcher_ignores_terminals_and_hermes() {
        let home = Path::new("/home/gustavo");

        // Must match real Estação I.A / legacy ai-memory binaries (including deleted inodes).
        assert!(is_estacao_executable_path(
            "/usr/lib/estacao-ai/estacao-ai (deleted)",
            Some(home)
        ));
        assert!(is_estacao_executable_path(
            "/usr/bin/estacao-ai",
            Some(home)
        ));
        assert!(is_estacao_executable_path(
            "/home/gustavo/.local/bin/estacao-ai",
            Some(home)
        ));
        assert!(is_estacao_executable_path(
            "/home/gustavo/.local/lib/estacao-ai/estacao-ai (deleted)",
            Some(home)
        ));
        assert!(is_estacao_executable_path(
            "/home/gustavo/.cargo/bin/ai-memory",
            Some(home)
        ));
        assert!(is_estacao_executable_path(
            "/usr/local/bin/estacao-ai",
            Some(home)
        ));

        // Must NEVER match Hermes, terminals, shells, or other tools in ~/.local/bin.
        assert!(!is_estacao_executable_path(
            "/home/gustavo/.local/bin/hermes",
            Some(home)
        ));
        assert!(!is_estacao_executable_path(
            "/home/gustavo/.local/bin/claude",
            Some(home)
        ));
        assert!(!is_estacao_executable_path("/usr/bin/bash", Some(home)));
        assert!(!is_estacao_executable_path(
            "/usr/bin/xfce4-terminal",
            Some(home)
        ));
        assert!(!is_estacao_executable_path(
            "/usr/bin/gnome-terminal-server",
            Some(home)
        ));
    }

    #[test]
    fn cmdline_matcher_targets_only_server_and_app_not_mcp_or_hooks() {
        assert!(cmdline_is_estacao_server(
            "/usr/lib/estacao-ai/estacao-ai (deleted)",
            b"/usr/bin/estacao-ai\0serve\0--transport\0http\0--enable-web\0"
        ));
        assert!(cmdline_is_estacao_server(
            "/home/gustavo/.local/bin/estacao-ai",
            b"estacao-ai\0--data-dir\0/home/gustavo/.local/share/estacao-ai\0app\0--no-open\0"
        ));
        assert!(cmdline_is_estacao_server(
            "/home/gustavo/.local/bin/estacao-ai-desktop",
            b"/home/gustavo/.local/bin/estacao-ai-desktop\0"
        ));

        // Active agent terminals using mcp-bridge or hooks must stay untouched.
        assert!(!cmdline_is_estacao_server(
            "/usr/lib/estacao-ai/estacao-ai",
            b"/usr/bin/estacao-ai\0mcp-bridge\0"
        ));
        assert!(!cmdline_is_estacao_server(
            "/usr/lib/estacao-ai/estacao-ai",
            b"/usr/bin/estacao-ai\0hook\0--agent\0claude-code\0"
        ));
    }

    #[test]
    fn local_url_detection_handles_loopback_only() {
        assert!(is_local_url("http://127.0.0.1:49374"));
        assert!(is_local_url("http://localhost:49374"));
        assert!(is_local_url("http://[::1]:49374"));
        assert!(!is_local_url("https://example.com"));
    }

    #[test]
    fn desktop_target_url_enrolls_local_ticket_and_leaves_remote_untouched() {
        let tmp = tempfile::tempdir().unwrap();
        let local = build_desktop_target_url("http://127.0.0.1:49374/web/chat", tmp.path());
        assert!(local.starts_with("http://127.0.0.1:49374/web/chat#estacao-vinculo="));
        assert!(tmp.path().join(".nostr-desktop").is_file());

        let remote = build_desktop_target_url("https://example.com/web/chat", tmp.path());
        assert_eq!(remote, "https://example.com/web/chat");
    }

    #[test]
    fn auto_setup_reruns_when_installed_exe_path_changes() {
        let tmp = tempfile::tempdir().unwrap();
        let marker = tmp.path().join(".auto-setup-v1");
        let old_exe = tmp.path().join("old-estacao-ai");
        let new_exe = tmp.path().join("new-estacao-ai");
        std::fs::write(&old_exe, b"old").unwrap();
        std::fs::write(&new_exe, b"new").unwrap();

        assert!(needs_auto_setup(&marker, &old_exe));

        // Legacy static marker forces one-time migration to recorded exe path.
        std::fs::write(&marker, "ok\n").unwrap();
        assert!(needs_auto_setup(&marker, &old_exe));

        // Matching recorded canonical path skips setup.
        std::fs::write(&marker, format!("{}\n", canonical_exe_marker(&old_exe))).unwrap();
        assert!(!needs_auto_setup(&marker, &old_exe));

        // Different executable path (e.g. ~/.local/bin -> /usr/bin) re-runs setup.
        assert!(needs_auto_setup(&marker, &new_exe));
    }
}
