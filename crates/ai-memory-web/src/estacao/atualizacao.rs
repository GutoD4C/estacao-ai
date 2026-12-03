//! Verificação e aplicação de atualizações da Estação I.A direto do GitHub.
//!
//! Consulta `https://api.github.com/repos/GutoD4C/estacao-ai/releases/latest`,
//! compara com `CARGO_PKG_VERSION` e, quando o usuário solicita, baixa o artefato
//! oficial da release, valida o `SHA256SUMS.txt` e aplica a atualização.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::http::autorizar;
use crate::state::WebState;

const GITHUB_REPO_PADRAO: &str = "GutoD4C/estacao-ai";
const VERSAO_ATUAL: &str = env!("CARGO_PKG_VERSION");
const CACHE_TTL: Duration = Duration::from_secs(15 * 60);
const TIMEOUT_CHECK: Duration = Duration::from_secs(8);
const TIMEOUT_DOWNLOAD: Duration = Duration::from_secs(180);
const MAX_DOWNLOAD_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Serialize)]
pub(crate) struct InfoAtualizacao {
    pub versao_atual: String,
    pub versao_disponivel: Option<String>,
    pub tag: Option<String>,
    pub disponivel: bool,
    pub titulo: Option<String>,
    pub notas: Option<String>,
    pub url_release: Option<String>,
    pub publicado_em: Option<String>,
    pub asset_nome: Option<String>,
    pub asset_url: Option<String>,
    pub sha256_url: Option<String>,
    pub pode_aplicar_direto: bool,
    pub erro: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct QueryAtualizacao {
    #[serde(default)]
    forcar: Option<String>,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    published_at: Option<String>,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Debug, Clone, Deserialize)]
struct GithubAsset {
    name: String,
    browser_download_url: String,
}

#[derive(Serialize)]
struct RespostaAplicar {
    ok: bool,
    versao: Option<String>,
    mensagem: String,
    reiniciando: bool,
    arquivo_baixado: Option<String>,
}

struct CacheEntrada {
    em: Instant,
    info: InfoAtualizacao,
}

fn cache() -> &'static Mutex<Option<CacheEntrada>> {
    static CACHE: OnceLock<Mutex<Option<CacheEntrada>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(None))
}

fn repo_github() -> String {
    std::env::var("ESTACAO_UPDATE_REPO")
        .ok()
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| GITHUB_REPO_PADRAO.to_owned())
}

pub(crate) fn normalizar_versao(raw: &str) -> Option<(u64, u64, u64)> {
    let limpa = raw
        .trim()
        .trim_start_matches("estacao-")
        .trim_start_matches('v')
        .trim_start_matches('V');
    let sem_sufixo = limpa.split(['-', '+']).next()?;
    let mut partes = sem_sufixo.split('.');
    let major = partes.next()?.parse::<u64>().ok()?;
    let minor = partes.next()?.parse::<u64>().ok()?;
    let patch = partes.next().unwrap_or("0").parse::<u64>().ok()?;
    Some((major, minor, patch))
}

pub(crate) fn ha_atualizacao(atual: &str, remota: &str) -> bool {
    match (normalizar_versao(atual), normalizar_versao(remota)) {
        (Some(a), Some(r)) => r > a,
        _ => false,
    }
}

fn versao_legivel(tag: &str) -> String {
    match normalizar_versao(tag) {
        Some((a, b, c)) => format!("{a}.{b}.{c}"),
        None => tag.trim().to_owned(),
    }
}

fn escolher_asset<'a>(assets: &'a [GithubAsset], os: &str, arch: &str) -> Option<&'a GithubAsset> {
    match (os, arch) {
        ("linux", "x86_64") => assets
            .iter()
            .find(|a| a.name.ends_with("_amd64.deb"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.ends_with("-linux-x86_64.tar.gz"))
            }),
        ("linux", "aarch64") => assets
            .iter()
            .find(|a| a.name.ends_with("_arm64.deb"))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.ends_with("-linux-aarch64.tar.gz"))
            }),
        ("windows", "x86_64") => assets
            .iter()
            .find(|a| a.name.ends_with(".exe") && a.name.to_ascii_lowercase().contains("setup"))
            .or_else(|| assets.iter().find(|a| a.name.ends_with(".exe")))
            .or_else(|| {
                assets
                    .iter()
                    .find(|a| a.name.ends_with("-windows-x86_64.zip"))
            }),
        ("macos", "aarch64") => assets
            .iter()
            .find(|a| a.name.ends_with("-macos-aarch64.tar.gz") || a.name.ends_with(".dmg")),
        _ => None,
    }
}

fn encontrar_sha256_asset(assets: &[GithubAsset]) -> Option<&GithubAsset> {
    assets
        .iter()
        .find(|a| a.name.eq_ignore_ascii_case("SHA256SUMS.txt"))
}

pub(crate) fn extrair_sha256_esperado(conteudo: &str, nome_arquivo: &str) -> Option<String> {
    for linha in conteudo.lines() {
        let partes: Vec<&str> = linha.split_whitespace().collect();
        if partes.len() >= 2 {
            let hash = partes[0].trim().to_ascii_lowercase();
            let nome = partes[1].trim().trim_start_matches('*');
            if nome == nome_arquivo
                && hash.len() == 64
                && hash.chars().all(|c| c.is_ascii_hexdigit())
            {
                return Some(hash);
            }
        }
    }
    None
}

async fn consultar_github_release() -> Result<GithubRelease, String> {
    let repo = repo_github();
    let url = format!("https://api.github.com/repos/{repo}/releases/latest");
    let client = reqwest::Client::builder()
        .timeout(TIMEOUT_CHECK)
        .user_agent(format!("estacao-ai/{VERSAO_ATUAL}"))
        .build()
        .map_err(|e| format!("erro ao criar cliente HTTP: {e}"))?;

    let mut req = client
        .get(&url)
        .header("Accept", "application/vnd.github+json");
    if let Ok(token) = std::env::var("GITHUB_TOKEN")
        .or_else(|_| std::env::var("GH_TOKEN"))
        .map(|s| s.trim().to_owned())
        && !token.is_empty()
    {
        req = req.bearer_auth(token);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| format!("não foi possível consultar o GitHub: {e}"))?;

    if !resp.status().is_success() {
        if resp.status() == reqwest::StatusCode::FORBIDDEN {
            return Err(
                "GitHub retornou HTTP 403 (limite de consultas da API atingido; aguarde alguns minutos ou use o link Ver no GitHub).".to_owned(),
            );
        }
        return Err(format!("GitHub retornou HTTP {}", resp.status()));
    }

    resp.json::<GithubRelease>()
        .await
        .map_err(|e| format!("resposta inválida do GitHub: {e}"))
}

fn montar_info(rel: &GithubRelease) -> InfoAtualizacao {
    let disponivel = ha_atualizacao(VERSAO_ATUAL, &rel.tag_name);
    let asset = escolher_asset(&rel.assets, std::env::consts::OS, std::env::consts::ARCH);
    let sha = encontrar_sha256_asset(&rel.assets);
    InfoAtualizacao {
        versao_atual: VERSAO_ATUAL.to_owned(),
        versao_disponivel: Some(versao_legivel(&rel.tag_name)),
        tag: Some(rel.tag_name.clone()),
        disponivel,
        titulo: rel.name.clone().filter(|s| !s.trim().is_empty()),
        notas: rel.body.clone().map(|b| {
            let trimmed = b.trim();
            if trimmed.chars().count() > 1200 {
                let prefix: String = trimmed.chars().take(1200).collect();
                format!("{prefix}…")
            } else {
                trimmed.to_owned()
            }
        }),
        url_release: rel.html_url.clone(),
        publicado_em: rel.published_at.clone(),
        asset_nome: asset.map(|a| a.name.clone()),
        asset_url: asset.map(|a| a.browser_download_url.clone()),
        sha256_url: sha.map(|a| a.browser_download_url.clone()),
        pode_aplicar_direto: asset.is_some(),
        erro: None,
    }
}

pub(crate) async fn api_atualizacao(Query(q): Query<QueryAtualizacao>) -> Response {
    let forcar = q.forcar.as_deref().is_some_and(|v| v == "1" || v == "true");
    if !forcar
        && let Ok(guard) = cache().lock()
        && let Some(entry) = guard.as_ref()
        && entry.em.elapsed() < CACHE_TTL
    {
        return Json(entry.info.clone()).into_response();
    }

    let info = match consultar_github_release().await {
        Ok(rel) => {
            let info = montar_info(&rel);
            if let Ok(mut guard) = cache().lock() {
                *guard = Some(CacheEntrada {
                    em: Instant::now(),
                    info: info.clone(),
                });
            }
            info
        }
        Err(erro) => InfoAtualizacao {
            versao_atual: VERSAO_ATUAL.to_owned(),
            versao_disponivel: None,
            tag: None,
            disponivel: false,
            titulo: None,
            notas: None,
            url_release: Some(format!("https://github.com/{}/releases", repo_github())),
            publicado_em: None,
            asset_nome: None,
            asset_url: None,
            sha256_url: None,
            pode_aplicar_direto: false,
            erro: Some(erro),
        },
    };

    Json(info).into_response()
}

async fn baixar_bytes_limitado(client: &reqwest::Client, url: &str) -> Result<Vec<u8>, String> {
    let parsed = reqwest::Url::parse(url).map_err(|_| "URL de download inválida".to_owned())?;
    let host = parsed.host_str().unwrap_or("");
    let host_permitido = host == "github.com"
        || host.ends_with(".githubusercontent.com")
        || host.ends_with(".github.com");
    if parsed.scheme() != "https" || !host_permitido {
        return Err(format!("origem de download não permitida: {host}"));
    }

    let resp = client
        .get(url)
        .send()
        .await
        .map_err(|e| format!("falha ao baixar arquivo do GitHub: {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("download falhou com HTTP {}", resp.status()));
    }
    if let Some(len) = resp.content_length()
        && len as usize > MAX_DOWNLOAD_BYTES
    {
        return Err("arquivo excede o limite de segurança de 128 MiB".to_owned());
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("erro ao ler corpo do download: {e}"))?;
    if bytes.len() > MAX_DOWNLOAD_BYTES {
        return Err("arquivo excede o limite de segurança de 128 MiB".to_owned());
    }
    Ok(bytes.to_vec())
}

#[cfg(target_os = "linux")]
fn substituir_binario_atomico(novo_bin: &Path, destino: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    let pai = destino
        .parent()
        .ok_or_else(|| "caminho do executável sem diretório pai".to_owned())?;
    let tmp = pai.join(format!(".estacao-ai-update-{}.tmp", std::process::id()));
    std::fs::copy(novo_bin, &tmp)
        .map_err(|e| format!("sem permissão para atualizar {}: {e}", destino.display()))?;
    std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755))
        .map_err(|e| format!("erro ao definir permissão executável: {e}"))?;
    std::fs::rename(&tmp, destino).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("erro ao substituir executável {}: {e}", destino.display())
    })?;
    Ok(())
}

fn eh_residuo_versao_antiga(nome: &str) -> bool {
    if matches!(
        nome,
        "estacao-ai (deleted)"
            | "ai-memory"
            | "ai-memory.exe"
            | "estacao-ai-desktop"
            | "estacao-ai-desktop.exe"
            | ".hooks.old"
            | ".hooks.new"
            | ".scripts.old"
            | ".scripts.new"
    ) {
        return true;
    }
    if nome.starts_with(".estacao-ai-update-") && nome.ends_with(".tmp") {
        return true;
    }
    for prefixo in [
        "estacao-ai.exe",
        "estacao-ai",
        "ai-memory.exe",
        "ai-memory",
        "estacao-ai-desktop.exe",
        "estacao-ai-desktop",
    ] {
        if let Some(resto) = nome.strip_prefix(prefixo)
            && (matches!(
                resto,
                ".old" | ".new" | ".bak" | ".tmp" | ".deleted" | " (deleted)"
            ) || resto.starts_with(".anterior-"))
        {
            return true;
        }
    }
    false
}

/// Remove sobras de atualizações anteriores (`.old`, `.new`, `.anterior-*`,
/// `(deleted)`, temporários e binários legados) em `dir`, preservando sempre
/// `ativo` se informado.
pub fn limpar_residuos_versoes_antigas_no_diretorio(dir: &Path, ativo: Option<&Path>) -> usize {
    let Ok(entradas) = std::fs::read_dir(dir) else {
        return 0;
    };
    let ativo_nome = ativo.and_then(|p| p.file_name()).map(PathBuf::from);
    let ativo_canon = ativo.and_then(|p| std::fs::canonicalize(p).ok());
    let mut removidos = 0usize;

    for entrada in entradas.flatten() {
        let os_nome = entrada.file_name();
        if ativo_nome
            .as_ref()
            .is_some_and(|a| a.as_os_str() == os_nome)
        {
            continue;
        }
        let nome = os_nome.to_string_lossy();
        if !eh_residuo_versao_antiga(&nome) {
            continue;
        }
        let caminho = entrada.path();
        if let Some(ref canon) = ativo_canon
            && std::fs::canonicalize(&caminho).ok().as_ref() == Some(canon)
        {
            continue;
        }
        let ok = if caminho.is_dir() && !caminho.is_symlink() {
            std::fs::remove_dir_all(&caminho).is_ok()
        } else {
            std::fs::remove_file(&caminho).is_ok()
        };
        if ok {
            removidos += 1;
        }
    }
    removidos
}

/// Remove arquivos em `dir` cujo nome começa com `prefixo` e termina com
/// `sufixo`, preservando `manter_nome` quando informado.
pub fn limpar_arquivos_por_prefixo(
    dir: &Path,
    prefixo: &str,
    sufixo: &str,
    manter_nome: Option<&str>,
) -> usize {
    let Ok(entradas) = std::fs::read_dir(dir) else {
        return 0;
    };
    let mut removidos = 0usize;
    for entrada in entradas.flatten() {
        let caminho = entrada.path();
        if !caminho.is_file() {
            continue;
        }
        let os_nome = entrada.file_name();
        let Some(nome) = os_nome.to_str() else {
            continue;
        };
        if Some(nome) == manter_nome {
            continue;
        }
        if nome.starts_with(prefixo)
            && nome.ends_with(sufixo)
            && std::fs::remove_file(&caminho).is_ok()
        {
            removidos += 1;
        }
    }
    removidos
}

fn mesmo_executavel(a: &Path, b_canon: &Path) -> bool {
    std::fs::canonicalize(a).is_ok_and(|c| c == b_canon)
}

/// Remove cópias sombra antigas em diretórios do usuário (`~/.local/bin`,
/// `~/.cargo/bin`, `~/bin`, `~/.local/lib/estacao-ai`, `%LOCALAPPDATA%\Programs\ai-memory`,
/// etc.) que apontem para versões distintas do executável `exe_atual`.
pub fn remover_binarios_sombra_usuario(
    exe_atual: &Path,
    home: &Path,
    local_app_data: Option<&Path>,
) -> usize {
    let exe_canon = std::fs::canonicalize(exe_atual).unwrap_or_else(|_| exe_atual.to_path_buf());
    let mut removidos = 0usize;

    if let Some(pai) = exe_atual.parent() {
        removidos += limpar_residuos_versoes_antigas_no_diretorio(pai, Some(exe_atual));
    }

    for rel in [".local/bin", ".local/lib/estacao-ai", ".cargo/bin", "bin"] {
        let dir = home.join(rel);
        removidos += limpar_residuos_versoes_antigas_no_diretorio(&dir, Some(exe_atual));
    }

    #[cfg(unix)]
    {
        for candidato in [
            home.join(".cargo/bin/estacao-ai"),
            home.join("bin/estacao-ai"),
            home.join(".local/lib/ai-memory"),
        ] {
            if std::fs::symlink_metadata(&candidato).is_ok()
                && !mesmo_executavel(&candidato, &exe_canon)
            {
                let ok = if candidato.is_dir() && !candidato.is_symlink() {
                    std::fs::remove_dir_all(&candidato).is_ok()
                } else {
                    std::fs::remove_file(&candidato).is_ok()
                };
                if ok {
                    removidos += 1;
                }
            }
        }
        let lib_exe = home.join(".local/lib/estacao-ai/estacao-ai");
        let bin_exe = home.join(".local/bin/estacao-ai");
        if lib_exe.exists()
            && !mesmo_executavel(
                &bin_exe,
                &lib_exe.canonicalize().unwrap_or_else(|_| lib_exe.clone()),
            )
            && std::fs::symlink_metadata(&bin_exe).is_ok()
            && std::fs::remove_file(&bin_exe).is_ok()
        {
            removidos += 1;
            let _ = std::os::unix::fs::symlink(&lib_exe, &bin_exe);
        }
    }

    #[cfg(windows)]
    {
        for bin_dir in [home.join(".cargo/bin"), home.join(".local/bin")] {
            let candidato = bin_dir.join("estacao-ai.exe");
            if candidato.exists()
                && !mesmo_executavel(&candidato, &exe_canon)
                && std::fs::remove_file(&candidato).is_ok()
            {
                removidos += 1;
            }
        }
    }

    if let Some(lad) = local_app_data {
        let prog_atual = lad.join("Programs/estacao-ai");
        removidos += limpar_residuos_versoes_antigas_no_diretorio(&prog_atual, Some(exe_atual));
        for legado in [
            lad.join("Programs/ai-memory"),
            lad.join("Programs/estacao-ai-desktop"),
        ] {
            if legado.exists()
                && !exe_canon.starts_with(&legado)
                && std::fs::remove_dir_all(&legado).is_ok()
            {
                removidos += 1;
            }
        }
    }

    removidos
}

#[cfg(target_os = "linux")]
fn copiar_diretorio_limpo(origem: &Path, destino: &Path) -> Result<(), String> {
    let pai = destino
        .parent()
        .ok_or_else(|| "diretório de destino sem pai".to_owned())?;
    let nome = destino
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("dir");
    let staging = pai.join(format!(".{nome}.new"));
    let backup = pai.join(format!(".{nome}.old"));
    if staging.exists() {
        let _ = std::fs::remove_dir_all(&staging);
    }
    if backup.exists() {
        let _ = std::fs::remove_dir_all(&backup);
    }
    copiar_arvore(origem, &staging)?;
    let havia_destino = destino.exists();
    if havia_destino {
        std::fs::rename(destino, &backup)
            .map_err(|e| format!("erro ao preparar troca de {}: {e}", destino.display()))?;
    }
    if let Err(e) = std::fs::rename(&staging, destino) {
        if havia_destino {
            let _ = std::fs::rename(&backup, destino);
        }
        let _ = std::fs::remove_dir_all(&staging);
        return Err(format!("erro ao ativar {}: {e}", destino.display()));
    }
    if backup.exists() {
        let _ = std::fs::remove_dir_all(&backup);
    }
    Ok(())
}

#[cfg(target_os = "linux")]
fn copiar_arvore(origem: &Path, destino: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;

    std::fs::create_dir_all(destino)
        .map_err(|e| format!("erro ao criar {}: {e}", destino.display()))?;
    for entrada in std::fs::read_dir(origem)
        .map_err(|e| format!("erro ao ler {}: {e}", origem.display()))?
        .flatten()
    {
        let meta = entrada
            .metadata()
            .map_err(|e| format!("erro ao inspecionar {}: {e}", entrada.path().display()))?;
        let dest_item = destino.join(entrada.file_name());
        if meta.is_dir() {
            copiar_arvore(&entrada.path(), &dest_item)?;
        } else if meta.is_file() {
            std::fs::copy(entrada.path(), &dest_item)
                .map_err(|e| format!("erro ao copiar {}: {e}", dest_item.display()))?;
            let mode = meta.permissions().mode();
            let _ = std::fs::set_permissions(&dest_item, std::fs::Permissions::from_mode(mode));
        }
    }
    Ok(())
}

pub(crate) fn nome_arquivo_seguro(nome: &str) -> Result<String, String> {
    let limpo = nome.trim();
    if limpo.is_empty()
        || limpo.contains('/')
        || limpo.contains('\\')
        || limpo.contains("..")
        || !limpo
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
    {
        return Err("Nome de arquivo de atualização inválido.".to_owned());
    }
    Ok(limpo.to_owned())
}

#[cfg(target_os = "linux")]
pub(crate) fn extrair_exec_start_path(stdout: &str) -> Option<&str> {
    stdout
        .split(';')
        .find_map(|part| {
            part.trim()
                .trim_start_matches('{')
                .trim()
                .strip_prefix("path=")
        })
        .map(|s| s.trim_end_matches('}').trim())
        .filter(|s| !s.is_empty())
}

#[cfg(target_os = "linux")]
fn servico_usuario_ativo_para_exe(exe_atual: &Path) -> bool {
    let ativo = std::process::Command::new("systemctl")
        .args(["--user", "is-active", "--quiet", "estacao-ai.service"])
        .status()
        .is_ok_and(|s| s.success());
    if !ativo {
        return false;
    }
    let Ok(out) = std::process::Command::new("systemctl")
        .args([
            "--user",
            "show",
            "-p",
            "ExecStart",
            "--value",
            "estacao-ai.service",
        ])
        .output()
    else {
        return false;
    };
    if !out.status.success() {
        return false;
    }
    let stdout = String::from_utf8_lossy(&out.stdout);
    let Some(path_token) = extrair_exec_start_path(&stdout) else {
        return false;
    };
    match (
        std::fs::canonicalize(path_token),
        std::fs::canonicalize(exe_atual),
    ) {
        (Ok(unit_exe), Ok(curr_exe)) => unit_exe == curr_exe,
        _ => Path::new(path_token) == exe_atual,
    }
}

#[cfg(target_os = "linux")]
fn agendar_reinicio_linux(exe_atual: &Path, data_dir: &Path) -> bool {
    let mut cmd = std::process::Command::new("systemd-run");
    cmd.args(["--user", "--collect", "--on-active=2s"]);
    if servico_usuario_ativo_para_exe(exe_atual) {
        cmd.args(["systemctl", "--user", "restart", "estacao-ai.service"]);
    } else {
        cmd.arg(exe_atual)
            .arg("--data-dir")
            .arg(data_dir)
            .args(["app", "--no-open"]);
    }
    cmd.status().is_ok_and(|status| status.success())
}

#[cfg(target_os = "linux")]
fn aplicar_deb_linux(
    deb_bytes: &[u8],
    nome_arquivo: &str,
    state: Arc<WebState>,
) -> Result<(String, bool, Option<String>), String> {
    let nome_seguro = nome_arquivo_seguro(nome_arquivo)?;
    let tmp_dir =
        tempfile::tempdir().map_err(|e| format!("erro ao criar pasta temporária: {e}"))?;
    let deb_path = tmp_dir.path().join(&nome_seguro);
    std::fs::write(&deb_path, deb_bytes).map_err(|e| format!("erro ao gravar .deb: {e}"))?;

    let extrair_dir = tmp_dir.path().join("extraido");
    std::fs::create_dir_all(&extrair_dir).map_err(|e| format!("erro ao criar pasta: {e}"))?;

    let status = std::process::Command::new("dpkg-deb")
        .arg("-x")
        .arg(&deb_path)
        .arg(&extrair_dir)
        .status()
        .map_err(|e| format!("erro ao executar dpkg-deb: {e}"))?;
    if !status.success() {
        return Err("dpkg-deb falhou ao extrair o pacote .deb".to_owned());
    }

    let novo_bin = extrair_dir.join("usr/lib/estacao-ai/estacao-ai");
    if !novo_bin.is_file() {
        return Err("binário estacao-ai não encontrado dentro do pacote .deb".to_owned());
    }

    let exe_atual = std::env::current_exe()
        .map_err(|e| format!("não foi possível localizar o executável atual: {e}"))?;

    // Tenta substituir o executável atual diretamente (instalação de usuário em ~/.local/...).
    if substituir_binario_atomico(&novo_bin, &exe_atual).is_ok() {
        if let Some(home) = std::env::var_os("HOME").map(PathBuf::from) {
            let exe_canon = std::fs::canonicalize(&exe_atual).unwrap_or_else(|_| exe_atual.clone());
            let lib_dir = home.join(".local/lib/estacao-ai");
            let lib_exe = lib_dir.join("estacao-ai");
            let bin_exe = home.join(".local/bin/estacao-ai");

            if lib_exe.exists() && !mesmo_executavel(&lib_exe, &exe_canon) {
                let _ = substituir_binario_atomico(&novo_bin, &lib_exe);
            }
            if lib_dir.is_dir() {
                for pasta in ["hooks", "scripts"] {
                    let src = extrair_dir.join("usr/lib/estacao-ai").join(pasta);
                    if src.is_dir() {
                        let _ = copiar_diretorio_limpo(&src, &lib_dir.join(pasta));
                    }
                }
            }
            if lib_exe.exists() {
                let lib_canon = std::fs::canonicalize(&lib_exe).unwrap_or_else(|_| lib_exe.clone());
                if !mesmo_executavel(&bin_exe, &lib_canon) {
                    if std::fs::symlink_metadata(&bin_exe).is_ok() {
                        let _ = std::fs::remove_file(&bin_exe);
                    }
                    if let Some(pai) = bin_exe.parent() {
                        let _ = std::fs::create_dir_all(pai);
                    }
                    if std::os::unix::fs::symlink(&lib_exe, &bin_exe).is_err() {
                        let _ = substituir_binario_atomico(&novo_bin, &bin_exe);
                    }
                }
            } else if bin_exe.exists() && !mesmo_executavel(&bin_exe, &exe_canon) {
                let _ = substituir_binario_atomico(&novo_bin, &bin_exe);
            }
            remover_binarios_sombra_usuario(&exe_atual, &home, None);
        } else if let Some(pai) = exe_atual.parent() {
            limpar_residuos_versoes_antigas_no_diretorio(pai, Some(&exe_atual));
        }
        // O reinício precisa sobreviver ao encerramento do runtime do servidor.
        let agendado = agendar_reinicio_linux(&exe_atual, state.wiki.data_dir());
        if !agendado {
            return Ok((
                "Atualização instalada. Feche e abra novamente a Estação I.A para ativá-la.".into(),
                false,
                None,
            ));
        }
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(650)).await;
            state.request_shutdown();
        });
        return Ok((
            "Atualização aplicada diretamente do GitHub! Reiniciando a Estação I.A…".to_owned(),
            true,
            None,
        ));
    }

    // Fallback para instalação de sistema (/usr/bin): salva em ~/Downloads e abre instalador.
    let destino_dir = std::env::var_os("HOME")
        .map(PathBuf::from)
        .map(|h| h.join("Downloads"))
        .filter(|d| d.is_dir())
        .unwrap_or_else(std::env::temp_dir);
    let salvo = destino_dir.join(&nome_seguro);
    std::fs::write(&salvo, deb_bytes).map_err(|e| format!("erro ao salvar .deb: {e}"))?;
    limpar_arquivos_por_prefixo(&destino_dir, "estacao-ai_", ".deb", Some(&nome_seguro));
    let _ = std::process::Command::new("xdg-open").arg(&salvo).spawn();
    Ok((
        format!(
            "Pacote baixado e verificado em {}. Conclua a instalação pelo instalador do sistema ou execute `sudo apt install ./{}`.",
            salvo.display(),
            nome_seguro
        ),
        false,
        Some(salvo.display().to_string()),
    ))
}

#[cfg(windows)]
fn aplicar_exe_windows(
    exe_bytes: &[u8],
    nome_arquivo: &str,
    state: Arc<WebState>,
) -> Result<(String, bool, Option<String>), String> {
    let nome_seguro = nome_arquivo_seguro(nome_arquivo)?;
    let sufixo = uuid::Uuid::new_v4().simple();
    let temp_dir = std::env::temp_dir();
    limpar_arquivos_por_prefixo(&temp_dir, "estacao-update-", ".exe", None);
    let destino = temp_dir.join(format!("estacao-update-{sufixo}-{nome_seguro}"));
    std::fs::write(&destino, exe_bytes).map_err(|e| format!("erro ao gravar instalador: {e}"))?;
    std::process::Command::new(&destino)
        .spawn()
        .map_err(|e| format!("erro ao abrir o instalador: {e}"))?;

    // Fecha cooperativamente o supervisor/bandeja e o servidor HTTP logo após
    // enviar a resposta ao navegador, evitando conflito de arquivo em uso.
    let stop_file = state.wiki.data_dir().join("service-host.stop");
    let state_clone = Arc::clone(&state);
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(650)).await;
        let _ = std::fs::write(&stop_file, b"update");
        state_clone.request_shutdown();
    });

    Ok((
        "Instalador oficial baixado e verificado. Fechando esta versão automaticamente para atualizar sem conflitos…".to_owned(),
        true,
        Some(destino.display().to_string()),
    ))
}

pub(crate) async fn api_aplicar_atualizacao(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let rel = match consultar_github_release().await {
        Ok(r) => r,
        Err(erro) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(RespostaAplicar {
                    ok: false,
                    versao: None,
                    mensagem: erro,
                    reiniciando: false,
                    arquivo_baixado: None,
                }),
            )
                .into_response();
        }
    };

    if !ha_atualizacao(VERSAO_ATUAL, &rel.tag_name) {
        return Json(RespostaAplicar {
            ok: true,
            versao: Some(VERSAO_ATUAL.to_owned()),
            mensagem: format!("A Estação I.A já está na versão mais recente ({VERSAO_ATUAL})."),
            reiniciando: false,
            arquivo_baixado: None,
        })
        .into_response();
    }

    let Some(asset) = escolher_asset(&rel.assets, std::env::consts::OS, std::env::consts::ARCH)
    else {
        return (
            StatusCode::NOT_FOUND,
            Json(RespostaAplicar {
                ok: false,
                versao: Some(versao_legivel(&rel.tag_name)),
                mensagem:
                    "Nenhum pacote compatível com este sistema foi encontrado na release do GitHub."
                        .to_owned(),
                reiniciando: false,
                arquivo_baixado: None,
            }),
        )
            .into_response();
    };

    let client = match reqwest::Client::builder()
        .timeout(TIMEOUT_DOWNLOAD)
        .user_agent(format!("estacao-ai/{VERSAO_ATUAL}"))
        .build()
    {
        Ok(c) => c,
        Err(e) => {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(RespostaAplicar {
                    ok: false,
                    versao: None,
                    mensagem: format!("erro ao criar cliente HTTP: {e}"),
                    reiniciando: false,
                    arquivo_baixado: None,
                }),
            )
                .into_response();
        }
    };

    let bytes = match baixar_bytes_limitado(&client, &asset.browser_download_url).await {
        Ok(b) => b,
        Err(erro) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(RespostaAplicar {
                    ok: false,
                    versao: Some(versao_legivel(&rel.tag_name)),
                    mensagem: erro,
                    reiniciando: false,
                    arquivo_baixado: None,
                }),
            )
                .into_response();
        }
    };

    // Exige SHA256SUMS.txt publicado e hash correspondente na release (fail-closed).
    let Some(sha_asset) = encontrar_sha256_asset(&rel.assets) else {
        return (
            StatusCode::BAD_GATEWAY,
            Json(RespostaAplicar {
                ok: false,
                versao: Some(versao_legivel(&rel.tag_name)),
                mensagem:
                    "SHA256SUMS.txt ausente na release do GitHub. Atualização cancelada por segurança."
                        .to_owned(),
                reiniciando: false,
                arquivo_baixado: None,
            }),
        )
            .into_response();
    };
    match baixar_bytes_limitado(&client, &sha_asset.browser_download_url).await {
        Ok(sha_bytes) => {
            let texto = String::from_utf8_lossy(&sha_bytes);
            let Some(esperado) = extrair_sha256_esperado(&texto, &asset.name) else {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(RespostaAplicar {
                        ok: false,
                        versao: Some(versao_legivel(&rel.tag_name)),
                        mensagem: "Hash SHA-256 do pacote não encontrado em SHA256SUMS.txt. Atualização cancelada por segurança.".to_owned(),
                        reiniciando: false,
                        arquivo_baixado: None,
                    }),
                )
                    .into_response();
            };
            let calculado = format!("{:x}", Sha256::digest(&bytes));
            if calculado != esperado {
                return (
                    StatusCode::BAD_GATEWAY,
                    Json(RespostaAplicar {
                        ok: false,
                        versao: Some(versao_legivel(&rel.tag_name)),
                        mensagem: "Falha na verificação SHA-256 do arquivo baixado. Atualização cancelada por segurança.".to_owned(),
                        reiniciando: false,
                        arquivo_baixado: None,
                    }),
                )
                    .into_response();
            }
        }
        Err(erro) => {
            return (
                StatusCode::BAD_GATEWAY,
                Json(RespostaAplicar {
                    ok: false,
                    versao: Some(versao_legivel(&rel.tag_name)),
                    mensagem: format!("Não foi possível baixar SHA256SUMS.txt: {erro}"),
                    reiniciando: false,
                    arquivo_baixado: None,
                }),
            )
                .into_response();
        }
    }

    let resultado: Result<(String, bool, Option<String>), String> = {
        #[cfg(target_os = "linux")]
        {
            if asset.name.ends_with(".deb") {
                aplicar_deb_linux(&bytes, &asset.name, Arc::clone(&state))
            } else {
                Err("Formato de pacote Linux não suportado para aplicação automática.".to_owned())
            }
        }
        #[cfg(windows)]
        {
            aplicar_exe_windows(&bytes, &asset.name, Arc::clone(&state))
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Err("Aplicação automática suportada em Linux (.deb) e Windows (.exe). Baixe o arquivo pela página da release.".to_owned())
        }
    };

    match resultado {
        Ok((mensagem, reiniciando, arquivo_baixado)) => {
            if let Ok(mut guard) = cache().lock() {
                *guard = None;
            }
            Json(RespostaAplicar {
                ok: true,
                versao: Some(versao_legivel(&rel.tag_name)),
                mensagem,
                reiniciando,
                arquivo_baixado,
            })
            .into_response()
        }
        Err(erro) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(RespostaAplicar {
                ok: false,
                versao: Some(versao_legivel(&rel.tag_name)),
                mensagem: erro,
                reiniciando: false,
                arquivo_baixado: None,
            }),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizar_e_comparar_versoes_funciona() {
        assert_eq!(normalizar_versao("1.5.0"), Some((1, 5, 0)));
        assert_eq!(normalizar_versao("estacao-1.6.0"), Some((1, 6, 0)));
        assert_eq!(normalizar_versao("v2.0.1-rc1"), Some((2, 0, 1)));
        assert!(ha_atualizacao("1.5.0", "estacao-1.5.1"));
        assert!(ha_atualizacao("1.5.0", "estacao-1.6.0"));
        assert!(!ha_atualizacao("1.5.0", "estacao-1.5.0"));
        assert!(!ha_atualizacao("1.5.0", "estacao-1.4.9"));
    }

    #[test]
    fn extrair_sha256_esperado_le_formato_sha256sum() {
        let hash = "38c8a735f30a9569ae9e2f45035a4d5c8848ad7ef3842b7a4dcabcfa5ccee162";
        let txt = format!("{hash}  estacao-ai_1.5.0_amd64.deb\n");
        assert_eq!(
            extrair_sha256_esperado(&txt, "estacao-ai_1.5.0_amd64.deb").as_deref(),
            Some(hash)
        );
        assert_eq!(extrair_sha256_esperado(&txt, "outro.deb"), None);
    }

    #[test]
    fn escolher_asset_prioriza_deb_linux_e_exe_windows() {
        let assets = vec![
            GithubAsset {
                name: "SHA256SUMS.txt".into(),
                browser_download_url: "https://github.com/a/b/SHA256SUMS.txt".into(),
            },
            GithubAsset {
                name: "estacao-ai_1.6.0_amd64.deb".into(),
                browser_download_url: "https://github.com/a/b/estacao-ai_1.6.0_amd64.deb".into(),
            },
            GithubAsset {
                name: "Estacao-ai-Setup-win10-11-x64.exe".into(),
                browser_download_url: "https://github.com/a/b/Estacao-ai-Setup-win10-11-x64.exe"
                    .into(),
            },
        ];
        assert_eq!(
            escolher_asset(&assets, "linux", "x86_64").map(|a| a.name.as_str()),
            Some("estacao-ai_1.6.0_amd64.deb")
        );
        assert_eq!(
            escolher_asset(&assets, "windows", "x86_64").map(|a| a.name.as_str()),
            Some("Estacao-ai-Setup-win10-11-x64.exe")
        );
    }

    #[test]
    fn nome_arquivo_seguro_rejeita_path_traversal() {
        assert_eq!(
            nome_arquivo_seguro("estacao-ai_1.7.0_amd64.deb").as_deref(),
            Ok("estacao-ai_1.7.0_amd64.deb")
        );
        assert!(nome_arquivo_seguro("../evil.deb").is_err());
        assert!(nome_arquivo_seguro("/etc/passwd").is_err());
        assert!(nome_arquivo_seguro("..\\evil.exe").is_err());
        assert!(nome_arquivo_seguro("").is_err());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn extrair_exec_start_path_le_formato_systemd() {
        let linha = "{ path=/usr/bin/estacao-ai ; argv[]=/usr/bin/estacao-ai serve --transport http --enable-web ; ignore_errors=no }";
        assert_eq!(extrair_exec_start_path(linha), Some("/usr/bin/estacao-ai"));
        assert_eq!(extrair_exec_start_path("argv[]=/bin/true"), None);
    }

    #[test]
    fn limpar_residuos_versoes_antigas_remove_sobras_e_preserva_ativo() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let ativo = tmp.path().join("estacao-ai");
        let anterior = tmp.path().join("estacao-ai.anterior-1907281e9489");
        let deleted = tmp.path().join("estacao-ai (deleted)");
        let old = tmp.path().join("estacao-ai.old");
        let new = tmp.path().join("estacao-ai.new");
        let legado = tmp.path().join("ai-memory");
        let icone = tmp.path().join("estacao-ai.ico");
        let hooks_old = tmp.path().join(".hooks.old");

        for f in [&ativo, &anterior, &deleted, &old, &new, &legado, &icone] {
            std::fs::write(f, b"x").expect("write");
        }
        std::fs::create_dir_all(&hooks_old).expect("mkdir");
        std::fs::write(hooks_old.join("stale"), b"1").expect("write");

        let removidos = limpar_residuos_versoes_antigas_no_diretorio(tmp.path(), Some(&ativo));
        assert_eq!(removidos, 6);
        assert!(ativo.exists());
        assert!(icone.exists());
        assert!(!anterior.exists());
        assert!(!deleted.exists());
        assert!(!old.exists());
        assert!(!new.exists());
        assert!(!legado.exists());
        assert!(!hooks_old.exists());
    }

    #[test]
    fn limpar_arquivos_por_prefixo_mantem_pacote_atual() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let antigo = tmp.path().join("estacao-ai_1.8.9_amd64.deb");
        let atual = tmp.path().join("estacao-ai_1.8.10_amd64.deb");
        let outro = tmp.path().join("notas.txt");
        for f in [&antigo, &atual, &outro] {
            std::fs::write(f, b"x").expect("write");
        }
        let n = limpar_arquivos_por_prefixo(
            tmp.path(),
            "estacao-ai_",
            ".deb",
            Some("estacao-ai_1.8.10_amd64.deb"),
        );
        assert_eq!(n, 1);
        assert!(!antigo.exists());
        assert!(atual.exists());
        assert!(outro.exists());
    }

    #[cfg(unix)]
    #[test]
    fn remover_binarios_sombra_usuario_limpa_duplicatas_e_recria_symlink() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let home = tmp.path();
        let lib_dir = home.join(".local/lib/estacao-ai");
        let local_bin = home.join(".local/bin");
        let cargo_bin = home.join(".cargo/bin");
        std::fs::create_dir_all(&lib_dir).expect("mkdir lib");
        std::fs::create_dir_all(&local_bin).expect("mkdir local bin");
        std::fs::create_dir_all(&cargo_bin).expect("mkdir cargo bin");

        let lib_exe = lib_dir.join("estacao-ai");
        let old_anterior = lib_dir.join("estacao-ai.anterior-abc");
        let dup_local = local_bin.join("estacao-ai");
        let deleted_local = local_bin.join("estacao-ai (deleted)");
        let stale_cargo = cargo_bin.join("estacao-ai");

        for f in [
            &lib_exe,
            &old_anterior,
            &dup_local,
            &deleted_local,
            &stale_cargo,
        ] {
            std::fs::write(f, b"bin").expect("write");
        }

        let removidos = remover_binarios_sombra_usuario(&lib_exe, home, None);
        assert!(removidos >= 4);
        assert!(lib_exe.exists());
        assert!(!old_anterior.exists());
        assert!(!deleted_local.exists());
        assert!(!stale_cargo.exists());
        assert!(
            std::fs::symlink_metadata(&dup_local)
                .expect("meta")
                .file_type()
                .is_symlink()
        );
    }

    #[test]
    fn montar_info_trunca_notas_multibyte_utf8_sem_panico() {
        let rel = GithubRelease {
            tag_name: "estacao-9.9.9".into(),
            name: Some("Estação I.A 9.9.9".into()),
            body: Some("çãé—".repeat(400)),
            html_url: None,
            published_at: None,
            assets: Vec::new(),
        };
        let info = montar_info(&rel);
        let notas = info.notas.expect("notas");
        assert!(notas.ends_with('…'));
        assert_eq!(notas.chars().count(), 1201);
    }
}
