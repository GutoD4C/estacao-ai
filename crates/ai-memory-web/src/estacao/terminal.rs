use std::collections::BTreeMap;
use std::convert::Infallible;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Path as UrlPath, State};
use axum::http::HeaderMap;
use axum::response::IntoResponse;
use axum::response::Response;
use axum::response::sse::{Event, KeepAlive, Sse};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use futures_util::stream::{self, Stream};
use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use serde::{Deserialize, Serialize};
use tokio::sync::broadcast;

use super::estado::{agora, estacao};
use super::http::{autorizar, erro};
use super::processo::{caminho_busca, cortar_saida, dirs_home, expandir_home, matar_grupo};
use crate::state::WebState;

/// Comandos pontuais legados do terminal param depois disso.
const TEMPO_TERMINAL: Duration = Duration::from_secs(5 * 60);
/// Limite de terminais PTY ativos simultaneamente na instância.
const MAX_TERMINAIS: usize = 16;
/// Histórico bruto retido por sessão para restauração imediata de abas.
const MAX_SCROLLBACK_BYTES: usize = 128 * 1024;

#[derive(Clone, Debug)]
enum EventoTerminal {
    Saida(Vec<u8>),
    Fim(Option<i32>),
}

/// Metadados públicos de uma instância persistente de terminal PTY.
#[derive(Clone, Serialize, Debug)]
pub(crate) struct InfoTerminal {
    pub id: String,
    pub nome: String,
    pub projeto_id: String,
    pub pasta: String,
    pub shell: String,
    pub cols: u16,
    pub rows: u16,
    pub vivo: bool,
    pub codigo: Option<i32>,
    pub criado_em: i64,
}

struct SessaoTerminal {
    id: String,
    nome: Mutex<String>,
    projeto_id: String,
    pasta: String,
    shell: String,
    cols: AtomicU16,
    rows: AtomicU16,
    vivo: AtomicBool,
    codigo: Mutex<Option<i32>>,
    criado_em: i64,
    scrollback: Mutex<Vec<u8>>,
    tx: broadcast::Sender<EventoTerminal>,
    writer: Mutex<Box<dyn Write + Send>>,
    master: Mutex<Box<dyn MasterPty + Send>>,
    child: Mutex<Box<dyn portable_pty::Child + Send + Sync>>,
}

impl SessaoTerminal {
    fn info(&self) -> InfoTerminal {
        InfoTerminal {
            id: self.id.clone(),
            nome: self
                .nome
                .lock()
                .map(|g| g.clone())
                .unwrap_or_else(|_| self.id.clone()),
            projeto_id: self.projeto_id.clone(),
            pasta: self.pasta.clone(),
            shell: self.shell.clone(),
            cols: self.cols.load(Ordering::Relaxed),
            rows: self.rows.load(Ordering::Relaxed),
            vivo: self.vivo.load(Ordering::Relaxed),
            codigo: self.codigo.lock().ok().and_then(|c| *c),
            criado_em: self.criado_em,
        }
    }

    fn escrever(&self, dados: &[u8]) -> Result<(), String> {
        if !self.vivo.load(Ordering::Relaxed) {
            return Err("Este terminal já foi encerrado. Abra uma nova aba ou reinicie.".into());
        }
        let mut w = self
            .writer
            .lock()
            .map_err(|_| "Falha ao acessar a escrita do terminal.".to_owned())?;
        w.write_all(dados)
            .and_then(|()| w.flush())
            .map_err(|e| format!("Falha ao enviar entrada para o terminal: {e}"))
    }

    fn redimensionar(&self, cols: u16, rows: u16) -> Result<(), String> {
        let cols = cols.clamp(20, 500);
        let rows = rows.clamp(5, 200);
        let m = self
            .master
            .lock()
            .map_err(|_| "Falha ao acessar o PTY do terminal.".to_owned())?;
        m.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })
        .map_err(|e| format!("Falha ao redimensionar PTY: {e}"))?;
        self.cols.store(cols, Ordering::Relaxed);
        self.rows.store(rows, Ordering::Relaxed);
        Ok(())
    }

    fn encerrar(&self) {
        self.vivo.store(false, Ordering::Relaxed);
        if let Ok(mut child) = self.child.lock() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

impl Drop for SessaoTerminal {
    fn drop(&mut self) {
        self.encerrar();
    }
}

/// Gerenciador de sessões PTY persistentes na instância da Estação.
pub(crate) struct GerenciadorTerminais {
    seq: AtomicU64,
    sessoes: Mutex<BTreeMap<String, Arc<SessaoTerminal>>>,
}

impl GerenciadorTerminais {
    pub(crate) fn new() -> Self {
        Self {
            seq: AtomicU64::new(1),
            sessoes: Mutex::new(BTreeMap::new()),
        }
    }

    pub(crate) fn listar(&self) -> Vec<InfoTerminal> {
        let Ok(map) = self.sessoes.lock() else {
            return Vec::new();
        };
        let mut lista: Vec<InfoTerminal> = map.values().map(|s| s.info()).collect();
        lista.sort_by_key(|s| (s.criado_em, s.id.clone()));
        lista
    }

    fn obter(&self, id: &str) -> Option<Arc<SessaoTerminal>> {
        self.sessoes.lock().ok()?.get(id).cloned()
    }

    pub(crate) fn abrir(
        &self,
        nome: Option<String>,
        projeto_id: Option<String>,
        pasta: Option<String>,
        cols: Option<u16>,
        rows: Option<u16>,
        comando_inicial: Option<String>,
    ) -> Result<InfoTerminal, String> {
        {
            let mut map = self
                .sessoes
                .lock()
                .map_err(|_| "Erro ao acessar terminais.".to_owned())?;
            if map.len() >= MAX_TERMINAIS {
                // Libera automaticamente sessões já encerradas antes de recusar um novo terminal.
                map.retain(|_, s| s.vivo.load(Ordering::Relaxed));
            }
            if map.len() >= MAX_TERMINAIS {
                return Err(format!(
                    "Limite de {MAX_TERMINAIS} terminais simultâneos atingido. Feche algum terminal antes de abrir outro."
                ));
            }
        }

        let dir = resolver_pasta_terminal(pasta.as_deref())?;
        let cols = cols.unwrap_or(110).clamp(20, 500);
        let rows = rows.unwrap_or(30).clamp(5, 200);
        let shell = detectar_shell_interativo();

        let pty_system = native_pty_system();
        let pair = pty_system
            .openpty(PtySize {
                rows,
                cols,
                pixel_width: 0,
                pixel_height: 0,
            })
            .map_err(|e| format!("Não consegui alocar um PTY: {e}"))?;

        let mut cmd = CommandBuilder::new(&shell);
        #[cfg(not(windows))]
        {
            if shell.ends_with("/bash") || shell == "bash" {
                cmd.arg("--login");
            }
            cmd.env("SHELL", &shell);
        }
        cmd.cwd(&dir);
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("PATH", caminho_busca());

        let child = pair
            .slave
            .spawn_command(cmd)
            .map_err(|e| format!("Não consegui iniciar o shell ({shell}): {e}"))?;
        drop(pair.slave);

        let reader = pair
            .master
            .try_clone_reader()
            .map_err(|e| format!("Falha ao abrir leitura do PTY: {e}"))?;
        let writer = pair
            .master
            .take_writer()
            .map_err(|e| format!("Falha ao abrir escrita do PTY: {e}"))?;

        let n = self.seq.fetch_add(1, Ordering::Relaxed);
        let id = format!(
            "term-{n}-{}",
            &uuid::Uuid::new_v4().simple().to_string()[..6]
        );
        let nome_final = nome
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Terminal {n}"));

        let (tx, _) = broadcast::channel(128);
        let sessao = Arc::new(SessaoTerminal {
            id: id.clone(),
            nome: Mutex::new(nome_final),
            projeto_id: projeto_id.unwrap_or_default().trim().to_owned(),
            pasta: dir.display().to_string(),
            shell: nome_shell_curto(&shell),
            cols: AtomicU16::new(cols),
            rows: AtomicU16::new(rows),
            vivo: AtomicBool::new(true),
            codigo: Mutex::new(None),
            criado_em: agora(),
            scrollback: Mutex::new(Vec::new()),
            tx,
            writer: Mutex::new(writer),
            master: Mutex::new(pair.master),
            child: Mutex::new(child),
        });

        spawn_leitor_pty(Arc::clone(&sessao), reader);

        if let Some(inicial) = comando_inicial
            .map(|c| c.trim().to_owned())
            .filter(|c| !c.is_empty())
        {
            let mut linha = inicial.into_bytes();
            linha.push(b'\r');
            let _ = sessao.escrever(&linha);
        }

        let info = sessao.info();
        self.sessoes
            .lock()
            .map_err(|_| "Erro ao registrar terminal.".to_owned())?
            .insert(id, sessao);
        Ok(info)
    }

    pub(crate) fn fechar(&self, id: &str) -> Result<(), String> {
        let removida = self
            .sessoes
            .lock()
            .map_err(|_| "Erro ao acessar terminais.".to_owned())?
            .remove(id)
            .ok_or_else(|| "Terminal não encontrado.".to_owned())?;
        tokio::task::spawn_blocking(move || {
            removida.encerrar();
        });
        Ok(())
    }

    pub(crate) fn renomear(&self, id: &str, novo_nome: &str) -> Result<InfoTerminal, String> {
        let limpa = novo_nome.trim();
        if limpa.is_empty() {
            return Err("Informe um nome para o terminal.".into());
        }
        let s = self
            .obter(id)
            .ok_or_else(|| "Terminal não encontrado.".to_owned())?;
        if let Ok(mut nome) = s.nome.lock() {
            *nome = limpa.chars().take(48).collect();
        }
        Ok(s.info())
    }

    #[cfg(all(test, unix))]
    pub(super) fn enviar_entrada(&self, id: &str, dados: &[u8]) -> Result<(), String> {
        let s = self
            .obter(id)
            .ok_or_else(|| "Terminal não encontrado.".to_owned())?;
        s.escrever(dados)
    }

    #[cfg(all(test, unix))]
    pub(super) fn redimensionar(&self, id: &str, cols: u16, rows: u16) -> Result<(), String> {
        let s = self
            .obter(id)
            .ok_or_else(|| "Terminal não encontrado.".to_owned())?;
        s.redimensionar(cols, rows)
    }

    #[cfg(all(test, unix))]
    pub(super) fn scrollback_perda_utf8(&self, id: &str) -> String {
        self.obter(id)
            .and_then(|s| {
                s.scrollback
                    .lock()
                    .ok()
                    .map(|b| String::from_utf8_lossy(&b).into_owned())
            })
            .unwrap_or_default()
    }
}

fn spawn_leitor_pty(sessao: Arc<SessaoTerminal>, mut reader: Box<dyn Read + Send>) {
    std::thread::Builder::new()
        .name(format!("estacao-pty-{}", sessao.id))
        .spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let chunk = buf[..n].to_vec();
                        if let Ok(mut sb) = sessao.scrollback.lock() {
                            sb.extend_from_slice(&chunk);
                            if sb.len() > MAX_SCROLLBACK_BYTES {
                                let excess = sb.len() - MAX_SCROLLBACK_BYTES;
                                sb.drain(..excess);
                                if sb.capacity() > MAX_SCROLLBACK_BYTES * 2 {
                                    sb.shrink_to(MAX_SCROLLBACK_BYTES);
                                }
                            }
                        }
                        let _ = sessao.tx.send(EventoTerminal::Saida(chunk));
                    }
                }
            }
            sessao.vivo.store(false, Ordering::Relaxed);
            let exit_code = sessao
                .child
                .lock()
                .ok()
                .and_then(|mut c| c.wait().ok())
                .map(|status| i32::try_from(status.exit_code()).unwrap_or(1));
            if let Ok(mut code_slot) = sessao.codigo.lock() {
                *code_slot = exit_code;
            }
            let _ = sessao.tx.send(EventoTerminal::Fim(exit_code));
        })
        .ok();
}

fn resolver_pasta_terminal(pasta: Option<&str>) -> Result<PathBuf, String> {
    let dir = match pasta.map(str::trim).filter(|s| !s.is_empty()) {
        None => dirs_home(),
        Some(p) => expandir_home(p),
    };
    if !dir.is_dir() {
        return Err(format!("Pasta não encontrada: {}", dir.display()));
    }
    Ok(std::fs::canonicalize(&dir).unwrap_or(dir))
}

fn detectar_shell_interativo() -> String {
    #[cfg(windows)]
    {
        for cand in ["pwsh.exe", "powershell.exe", "cmd.exe"] {
            if super::processo::cli_encontrada(cand) {
                return cand.to_owned();
            }
        }
        "powershell.exe".to_owned()
    }
    #[cfg(not(windows))]
    {
        if let Ok(sh) = std::env::var("SHELL") {
            let trimmed = sh.trim();
            if !trimmed.is_empty() && std::path::Path::new(trimmed).is_file() {
                return trimmed.to_owned();
            }
        }
        for cand in ["/bin/bash", "/usr/bin/bash", "/bin/zsh", "/bin/sh"] {
            if std::path::Path::new(cand).is_file() {
                return cand.to_owned();
            }
        }
        "sh".to_owned()
    }
}

fn nome_shell_curto(shell: &str) -> String {
    shell.rsplit(['/', '\\']).next().unwrap_or(shell).to_owned()
}

// ---------------------------------------------------------------- API HTTP Multi-Terminal PTY

#[derive(Deserialize)]
pub(crate) struct PedidoAbrirTerminal {
    #[serde(default)]
    nome: Option<String>,
    #[serde(default)]
    projeto_id: Option<String>,
    #[serde(default)]
    pasta: Option<String>,
    #[serde(default)]
    cols: Option<u16>,
    #[serde(default)]
    rows: Option<u16>,
    #[serde(default)]
    comando: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct PedidoEntradaTerminal {
    id: String,
    #[serde(default)]
    dados_b64: Option<String>,
    #[serde(default)]
    texto: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct PedidoRedimensionarTerminal {
    id: String,
    cols: u16,
    rows: u16,
}

#[derive(Deserialize)]
pub(crate) struct PedidoIdTerminal {
    id: String,
}

#[derive(Deserialize)]
pub(crate) struct PedidoRenomearTerminal {
    id: String,
    nome: String,
}

pub(crate) async fn api_terminais_listar(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let lista = estacao(&state).terminais.listar();
    Json(lista).into_response()
}

pub(crate) async fn api_terminais_abrir(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(pedido): Json<PedidoAbrirTerminal>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let mgr = Arc::clone(&estacao(&state).terminais);
    let res = tokio::task::spawn_blocking(move || {
        mgr.abrir(
            pedido.nome,
            pedido.projeto_id,
            pedido.pasta,
            pedido.cols,
            pedido.rows,
            pedido.comando,
        )
    })
    .await
    .map_err(|e| format!("Falha ao abrir terminal: {e}"))
    .and_then(|r| r);
    match res {
        Ok(info) => Json(info).into_response(),
        Err(msg) => erro(msg),
    }
}

pub(crate) async fn api_terminais_stream(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    UrlPath(id): UrlPath<String>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let Some(sessao) = estacao(&state).terminais.obter(&id) else {
        return erro("Terminal não encontrado.");
    };

    // Subscreve antes de copiar o scrollback para não perder nenhum byte intermediário.
    let rx = sessao.tx.subscribe();
    let init_payload = {
        let scrollback = sessao
            .scrollback
            .lock()
            .map(|b| B64.encode(b.as_slice()))
            .unwrap_or_default();
        serde_json::json!({
            "info": sessao.info(),
            "scrollback_b64": scrollback,
        })
        .to_string()
    };

    enum StreamState {
        Init(String, broadcast::Receiver<EventoTerminal>),
        Live(broadcast::Receiver<EventoTerminal>),
        Closed,
    }

    let sse_stream: std::pin::Pin<Box<dyn Stream<Item = Result<Event, Infallible>> + Send>> =
        Box::pin(stream::unfold(
            StreamState::Init(init_payload, rx),
            |st| async move {
                match st {
                    StreamState::Init(payload, rx) => Some((
                        Ok(Event::default().event("init").data(payload)),
                        StreamState::Live(rx),
                    )),
                    StreamState::Live(mut rx) => loop {
                        match rx.recv().await {
                            Ok(EventoTerminal::Saida(bytes)) => {
                                let ev = Event::default().event("out").data(B64.encode(bytes));
                                return Some((Ok(ev), StreamState::Live(rx)));
                            }
                            Ok(EventoTerminal::Fim(codigo)) => {
                                let payload = serde_json::json!({ "codigo": codigo }).to_string();
                                let ev = Event::default().event("exit").data(payload);
                                return Some((Ok(ev), StreamState::Closed));
                            }
                            Err(broadcast::error::RecvError::Lagged(_)) => continue,
                            Err(broadcast::error::RecvError::Closed) => return None,
                        }
                    },
                    StreamState::Closed => None,
                }
            },
        ));

    Sse::new(sse_stream)
        .keep_alive(KeepAlive::default())
        .into_response()
}

pub(crate) async fn api_terminais_entrada(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(pedido): Json<PedidoEntradaTerminal>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let Some(sessao) = estacao(&state).terminais.obter(&pedido.id) else {
        return erro("Terminal não encontrado.");
    };
    let bytes = if let Some(b64) = pedido.dados_b64 {
        match B64.decode(b64.as_bytes()) {
            Ok(b) => b,
            Err(_) => return erro("Payload base64 inválido para entrada do terminal."),
        }
    } else if let Some(texto) = pedido.texto {
        texto.into_bytes()
    } else {
        return erro("Informe dados_b64 ou texto.");
    };
    let res = tokio::task::spawn_blocking(move || sessao.escrever(&bytes))
        .await
        .map_err(|e| format!("Falha ao gravar no terminal: {e}"))
        .and_then(|r| r);
    match res {
        Ok(()) => axum::http::StatusCode::NO_CONTENT.into_response(),
        Err(msg) => erro(msg),
    }
}

pub(crate) async fn api_terminais_redimensionar(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(pedido): Json<PedidoRedimensionarTerminal>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let Some(sessao) = estacao(&state).terminais.obter(&pedido.id) else {
        return erro("Terminal não encontrado.");
    };
    let res = tokio::task::spawn_blocking(move || sessao.redimensionar(pedido.cols, pedido.rows))
        .await
        .map_err(|e| format!("Falha ao redimensionar terminal: {e}"))
        .and_then(|r| r);
    match res {
        Ok(()) => axum::http::StatusCode::NO_CONTENT.into_response(),
        Err(msg) => erro(msg),
    }
}

pub(crate) async fn api_terminais_renomear(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(pedido): Json<PedidoRenomearTerminal>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    match estacao(&state).terminais.renomear(&pedido.id, &pedido.nome) {
        Ok(info) => Json(info).into_response(),
        Err(msg) => erro(msg),
    }
}

pub(crate) async fn api_terminais_fechar(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(pedido): Json<PedidoIdTerminal>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    match estacao(&state).terminais.fechar(&pedido.id) {
        Ok(()) => axum::http::StatusCode::NO_CONTENT.into_response(),
        Err(msg) => erro(msg),
    }
}

// ---------------------------------------------------------------- Legado one-shot POST /estacao/api/terminal

#[derive(Deserialize)]
pub(crate) struct PedidoTerminal {
    /// Pasta atual do terminal (vazia = pasta pessoal).
    #[serde(default)]
    pasta: String,
    comando: String,
}

#[derive(Serialize, Debug)]
pub(crate) struct RespostaTerminal {
    /// Pasta depois do comando (muda só com `cd`).
    pub(super) pasta: String,
    pub(super) saida: String,
    pub(super) codigo: Option<i32>,
}

/// Terminal pontual legado: um comando por vez na pasta escolhida.
pub(crate) async fn api_terminal(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(pedido): Json<PedidoTerminal>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    match rodar_terminal(&pedido.pasta, &pedido.comando).await {
        Ok(r) => Json(r).into_response(),
        Err(msg) => erro(msg),
    }
}

pub(super) async fn rodar_terminal(pasta: &str, comando: &str) -> Result<RespostaTerminal, String> {
    let pasta = if pasta.trim().is_empty() {
        dirs_home()
    } else {
        expandir_home(pasta.trim())
    };
    if !pasta.is_dir() {
        return Err(format!("Pasta não encontrada: {}", pasta.display()));
    }
    let comando = comando.trim();
    if comando.is_empty() {
        return Err("Digite um comando.".into());
    }
    let cd_composto = comando.contains("&&")
        || comando.contains("||")
        || comando.contains(';')
        || comando.contains('|')
        || comando.contains('\n');
    if !cd_composto && (comando == "cd" || comando.starts_with("cd ")) {
        let alvo = comando[2..].trim().trim_matches(|c| c == '"' || c == '\'');
        let destino = if alvo.is_empty() || alvo == "~" {
            dirs_home()
        } else {
            pasta.join(expandir_home(alvo))
        };
        return Ok(match std::fs::canonicalize(&destino) {
            Ok(d) if d.is_dir() => RespostaTerminal {
                pasta: d.display().to_string(),
                saida: String::new(),
                codigo: Some(0),
            },
            _ => RespostaTerminal {
                pasta: pasta.display().to_string(),
                saida: format!("cd: pasta não encontrada: {alvo}"),
                codigo: Some(1),
            },
        });
    }
    #[cfg(windows)]
    let mut cmd = {
        let mut c = tokio::process::Command::new("powershell");
        c.args(["-NoProfile", "-NonInteractive", "-Command", comando]);
        c
    };
    #[cfg(not(windows))]
    let mut cmd = {
        let mut c = tokio::process::Command::new("sh");
        c.args(["-c", comando]);
        c
    };
    cmd.current_dir(&pasta)
        .env("PATH", caminho_busca())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    #[cfg(unix)]
    cmd.process_group(0);
    let filho = cmd
        .spawn()
        .map_err(|e| format!("Não consegui iniciar o shell: {e}"))?;
    let pid = filho.id();
    let saida = match tokio::time::timeout(TEMPO_TERMINAL, filho.wait_with_output()).await {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => return Err(format!("Falha ao aguardar o comando: {e}")),
        Err(_) => {
            if let Some(pid) = pid {
                matar_grupo(pid);
            }
            return Err("O comando passou de 5 minutos e foi interrompido.".into());
        }
    };
    let mut texto = String::from_utf8_lossy(&saida.stdout).into_owned();
    texto.push_str(&String::from_utf8_lossy(&saida.stderr));
    cortar_saida(&mut texto);
    Ok(RespostaTerminal {
        pasta: pasta.display().to_string(),
        saida: texto,
        codigo: saida.status.code(),
    })
}
