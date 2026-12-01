//! Motor Lua 5.4 embutido (`mlua`) do núcleo autônomo da Estação I.A.
//!
//! O script `lua/kernel.lua` (ou a versão customizada em `<data_dir>/estacao/kernel.lua`)
//! define a arquitetura autônoma de execução sem exigir delegação manual:
//! calibrar/auto-substituir a LLM Geral, detectar/unificar projetos duplicados
//! e otimizar repetições com geração automática de relatórios e aprendizados.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use mlua::{Lua, LuaOptions, LuaSerdeExt, StdLib, Value as LuaValue};
use serde::{Deserialize, Serialize};

use super::estado::{Estacao, Estado, KernelConfig, agora, eh_conversa, estacao};
use super::http::autorizar;
use super::kernel_autonomo::{
    DiagnosticoRepeticoes, detectar_repeticoes_projeto, montar_snapshot_contextos,
    otimizar_projeto_autonomo,
};
use super::llm_geral::{
    alvo_mut, alvo_ref, calibrar_e_auto_substituir, listar_candidatos_llm, normalizar_dia_orcamento,
};
use super::unificacao::{
    PlanoUnificacao, executar_unificacao_fisica, planejar_unificacao_projetos,
    registrar_pagina_wiki, slugificar,
};
use crate::state::WebState;

pub(crate) const DEFAULT_KERNEL_LUA: &str = include_str!("lua/kernel.lua");
const MAX_MEMORIA_LUA_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Default, Deserialize)]
pub(crate) struct KernelQuery {
    #[serde(default)]
    pub projeto: Option<String>,
}

#[derive(Clone, Default, Deserialize)]
pub(crate) struct OpcoesCicloKernel {
    #[serde(default)]
    pub calibrar: bool,
    #[serde(default)]
    pub forcar_otimizacao: bool,
    #[serde(default)]
    pub projeto_id: String,
    #[serde(default)]
    pub max_otimizacoes: Option<usize>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(crate) struct KernelConfigUpdate {
    #[serde(default)]
    pub projeto_id: Option<String>,
    #[serde(default)]
    pub ativo: Option<bool>,
    #[serde(default)]
    pub intervalo_seg: Option<u64>,
    #[serde(default)]
    pub orcamento_tokens_ciclo: Option<u64>,
    #[serde(default)]
    pub orcamento_tokens_dia: Option<u64>,
    #[serde(default)]
    pub llm_ativa_chave: Option<String>,
    #[serde(default)]
    pub objetivo_inicial: Option<String>,
    #[serde(default)]
    pub script_lua: Option<String>,
    #[serde(default)]
    pub restaurar_padrao: bool,
}

fn sanitizar_id_pasta(raw: &str) -> String {
    let limpo: String = raw
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
        .collect();
    if limpo.is_empty() {
        "projeto".into()
    } else {
        limpo
    }
}

fn validar_projeto(e: &Estado, id: Option<&str>) -> Result<(), String> {
    if let Some(id) = id
        && e.projeto(id).is_none_or(eh_conversa)
    {
        return Err("Projeto inexistente.".into());
    }
    Ok(())
}

fn caminho_script_lua(est: &Estacao, projeto_id: Option<&str>) -> PathBuf {
    if let Some(pid) = projeto_id.filter(|s| !s.trim().is_empty()) {
        return est
            .dir
            .join("projetos")
            .join(sanitizar_id_pasta(pid))
            .join("kernel.lua");
    }
    est.dir.join("kernel.lua")
}

/// Lê o script `.lua` customizado do projeto (ou global), senão devolve o kernel embutido.
pub(crate) fn carregar_script_lua(est: &Estacao, projeto_id: Option<&str>) -> (String, bool) {
    let arq = caminho_script_lua(est, projeto_id);
    if let Ok(txt) = std::fs::read_to_string(&arq)
        && !txt.trim().is_empty()
    {
        return (txt, true);
    }
    (DEFAULT_KERNEL_LUA.to_owned(), false)
}

fn json_para_lua(lua: &Lua, val: &serde_json::Value) -> mlua::Result<LuaValue> {
    lua.to_value(val)
}

fn lua_para_json(lua: &Lua, val: LuaValue) -> mlua::Result<serde_json::Value> {
    lua.from_value(val)
}

/// Executa o ciclo completo do núcleo `.lua` e retorna o resumo serializado em JSON.
pub(crate) async fn executar_ciclo_kernel(
    state: Arc<WebState>,
    opcoes: OpcoesCicloKernel,
) -> Result<serde_json::Value, String> {
    let est = estacao(&state);
    let _trava_kernel = est.kernel_trava.lock().await;
    let alvo_pid = (!opcoes.projeto_id.trim().is_empty()).then_some(opcoes.projeto_id.as_str());
    let contexto = {
        let e = est.estado.lock().await;
        validar_projeto(&e, alvo_pid)?;
        alvo_pid.and_then(|id| e.projeto(id)).cloned()
    };
    let (codigo_lua, _customizado) = carregar_script_lua(&est, alvo_pid);

    let gasto_ciclo = Arc::new(tokio::sync::Mutex::new(0u64));
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));

    // VM Lua isolada sem `io`, `os`, `package` ou `debug`.
    let stdlib = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
    let lua = Lua::new_with(stdlib, LuaOptions::default())
        .map_err(|e| format!("Falha ao iniciar VM Lua 5.4: {e}"))?;
    lua.set_memory_limit(MAX_MEMORIA_LUA_BYTES)
        .map_err(|e| e.to_string())?;
    for funcao in ["loadfile", "dofile"] {
        lua.globals()
            .set(funcao, LuaValue::Nil)
            .map_err(|e| e.to_string())?;
    }

    let tbl = lua
        .create_table()
        .map_err(|e| format!("Falha ao criar módulo Lua `estacao`: {e}"))?;

    // estacao.registrar_log(msg)
    {
        let logs_ref = Arc::clone(&logs);
        let f = lua
            .create_function(move |_, msg: String| {
                if let Ok(mut g) = logs_ref.lock()
                    && g.len() < 200
                {
                    g.push(msg);
                }
                Ok(())
            })
            .map_err(|e| e.to_string())?;
        tbl.set("registrar_log", f).map_err(|e| e.to_string())?;
    }

    // estacao.obter_logs()
    {
        let logs_ref = Arc::clone(&logs);
        let f = lua
            .create_function(move |lua, ()| {
                let lista = logs_ref.lock().map(|g| g.clone()).unwrap_or_default();
                json_para_lua(lua, &serde_json::json!(lista))
            })
            .map_err(|e| e.to_string())?;
        tbl.set("obter_logs", f).map_err(|e| e.to_string())?;
    }

    // estacao.calibrar_llm_geral(forcar_benchmark, projeto_id)
    {
        let st = Arc::clone(&state);
        let gasto = Arc::clone(&gasto_ciclo);
        let alvo = alvo_pid.map(str::to_owned);
        let f = lua
            .create_async_function(move |lua, (forcar, pid): (Option<bool>, Option<String>)| {
                let pid = alvo.clone().or(pid);
                let st = Arc::clone(&st);
                let gasto = Arc::clone(&gasto);
                async move {
                    let mut g = gasto.lock().await;
                    let pid_opt = pid.as_deref().filter(|s| !s.trim().is_empty());
                    validar_projeto(&*estacao(&st).estado.lock().await, pid_opt)
                        .map_err(mlua::Error::external)?;
                    let res =
                        calibrar_e_auto_substituir(&st, pid_opt, forcar.unwrap_or(false), &mut g)
                            .await;
                    let json = serde_json::to_value(res).unwrap_or_default();
                    json_para_lua(&lua, &json)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("calibrar_llm_geral", f)
            .map_err(|e| e.to_string())?;
    }

    // estacao.listar_contextos()
    {
        let st = Arc::clone(&state);
        let alvo = alvo_pid.map(str::to_owned);
        let f = lua
            .create_async_function(move |lua, ()| {
                let alvo = alvo.clone();
                let st = Arc::clone(&st);
                async move {
                    let snap = montar_snapshot_contextos(&st, alvo.as_deref()).await;
                    json_para_lua(&lua, &snap)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("listar_contextos", f).map_err(|e| e.to_string())?;
    }

    // estacao.planejar_unificacao()
    if alvo_pid.is_none() {
        let st = Arc::clone(&state);
        let gasto = Arc::clone(&gasto_ciclo);
        let f = lua
            .create_async_function(move |lua, ()| {
                let st = Arc::clone(&st);
                let gasto = Arc::clone(&gasto);
                async move {
                    let mut g = gasto.lock().await;
                    let planos = planejar_unificacao_projetos(&st, &mut g).await;
                    let json =
                        serde_json::to_value(planos).unwrap_or_else(|_| serde_json::json!([]));
                    json_para_lua(&lua, &json)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("planejar_unificacao", f)
            .map_err(|e| e.to_string())?;
    }

    // estacao.unificar_projetos(plano)
    if alvo_pid.is_none() {
        let st = Arc::clone(&state);
        let f = lua
            .create_async_function(move |lua, val: LuaValue| {
                let st = Arc::clone(&st);
                async move {
                    let json = lua_para_json(&lua, val)?;
                    let plano: PlanoUnificacao =
                        serde_json::from_value(json).map_err(mlua::Error::external)?;
                    let llm_ativa = estacao(&st)
                        .estado
                        .lock()
                        .await
                        .kernel_config
                        .llm_ativa
                        .as_ref()
                        .map(|m| m.chave.clone())
                        .unwrap_or_else(|| "kernel-lua".into());
                    let res = match executar_unificacao_fisica(&st, &plano, &llm_ativa).await {
                        Ok(r) => serde_json::to_value(r).unwrap_or_default(),
                        Err(erro) => serde_json::json!({ "ok": false, "erro": erro }),
                    };
                    json_para_lua(&lua, &res)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("unificar_projetos", f).map_err(|e| e.to_string())?;
    }

    // estacao.detectar_repeticoes(projeto_id)
    {
        let st = Arc::clone(&state);
        let alvo = alvo_pid.map(str::to_owned);
        let f = lua
            .create_async_function(move |lua, projeto_id: String| {
                let projeto_id = alvo.clone().unwrap_or(projeto_id);
                let st = Arc::clone(&st);
                async move {
                    let res = detectar_repeticoes_projeto(&st, &projeto_id)
                        .await
                        .map(|d| serde_json::to_value(d).unwrap_or_default())
                        .unwrap_or(serde_json::Value::Null);
                    json_para_lua(&lua, &res)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("detectar_repeticoes", f)
            .map_err(|e| e.to_string())?;
    }

    // estacao.otimizar_projeto(projeto_id, diag)
    {
        let st = Arc::clone(&state);
        let gasto = Arc::clone(&gasto_ciclo);
        let alvo = alvo_pid.map(str::to_owned);
        let f = lua
            .create_async_function(move |lua, (projeto_id, diag_val): (String, LuaValue)| {
                let projeto_id = alvo.clone().unwrap_or(projeto_id);
                let st = Arc::clone(&st);
                let gasto = Arc::clone(&gasto);
                async move {
                    let diag: DiagnosticoRepeticoes = match lua_para_json(&lua, diag_val)
                        .ok()
                        .and_then(|v| serde_json::from_value(v).ok())
                    {
                        Some(d) => d,
                        None => match detectar_repeticoes_projeto(&st, &projeto_id).await {
                            Some(d) => d,
                            None => {
                                return json_para_lua(
                                    &lua,
                                    &serde_json::json!({ "ok": false, "erro": "Projeto não encontrado" }),
                                );
                            }
                        },
                    };
                    let mut g = gasto.lock().await;
                    let res = match otimizar_projeto_autonomo(&st, &projeto_id, &diag, &mut g).await {
                        Ok(r) => serde_json::to_value(r).unwrap_or_default(),
                        Err(erro) => serde_json::json!({ "ok": false, "erro": erro }),
                    };
                    json_para_lua(&lua, &res)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("otimizar_projeto", f).map_err(|e| e.to_string())?;
    }

    // estacao.registrar_aprendizado(escopo, categoria, titulo, conteudo, links)
    {
        let st = Arc::clone(&state);
        let escopo_projeto = contexto.as_ref().map(|p| {
            if p.memoria.trim().is_empty() {
                format!("default/{}", slugificar(&p.nome))
            } else {
                p.memoria.clone()
            }
        });
        let f = lua
            .create_async_function(
                move |lua,
                      (escopo, categoria, titulo, conteudo, links_val): (
                    String,
                    String,
                    String,
                    String,
                    LuaValue,
                )| {
                    let escopo = escopo_projeto.clone().unwrap_or(escopo);
                    let st = Arc::clone(&st);
                    async move {
                        let links: Vec<String> = lua_para_json(&lua, links_val)
                            .ok()
                            .and_then(|v| serde_json::from_value(v).ok())
                            .unwrap_or_default();
                        let dir = match categoria.trim() {
                            "decisions" | "gotchas" | "_rules" | "concepts" => categoria.trim(),
                            _ => "concepts",
                        };
                        let slug = slugificar(&titulo);
                        let caminho = format!("{dir}/{slug}.md");
                        let ok = registrar_pagina_wiki(
                            &st,
                            &escopo,
                            &caminho,
                            &titulo,
                            dir.trim_end_matches('s'),
                            &conteudo,
                            &links,
                        )
                        .await
                        .is_ok();
                        Ok(ok)
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        tbl.set("registrar_aprendizado", f)
            .map_err(|e| e.to_string())?;
    }

    lua.globals()
        .set("estacao", tbl)
        .map_err(|e| format!("Falha ao registrar global Lua `estacao`: {e}"))?;

    lua.load(&codigo_lua)
        .set_name("kernel.lua")
        .exec_async()
        .await
        .map_err(|e| format!("Erro de sintaxe/execução ao carregar kernel.lua: {e}"))?;

    let func: mlua::Function = lua
        .globals()
        .get("kernel_ciclo")
        .map_err(|e| format!("Função global `kernel_ciclo` ausente em kernel.lua: {e}"))?;

    let arg_json = serde_json::json!({
        "calibrar": opcoes.calibrar,
        "forcar_otimizacao": opcoes.forcar_otimizacao,
        "projeto_id": opcoes.projeto_id,
        "max_otimizacoes": opcoes.max_otimizacoes.unwrap_or(2),
    });
    let arg_lua = json_para_lua(&lua, &arg_json).map_err(|e| e.to_string())?;
    let ret_lua = func
        .call_async::<LuaValue>(arg_lua)
        .await
        .map_err(|e| format!("Erro durante execução de `kernel_ciclo`: {e}"))?;

    let mut saida = lua_para_json(&lua, ret_lua).map_err(|e| e.to_string())?;
    let tokens_ciclo = *gasto_ciclo.lock().await;
    let unif_qtd = saida
        .get("unificacoes")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let otim_qtd = saida
        .get("otimizacoes")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let troc_qtd = saida
        .get("substituicoes")
        .and_then(|v| v.as_array())
        .map(|a| a.len())
        .unwrap_or(0);
    let resumo = format!(
        "Ciclo concluído: {unif_qtd} unificação(ões), {otim_qtd} otimização(ões), {troc_qtd} troca(s) de LLM ({tokens_ciclo} tokens)."
    );
    if let Some(obj) = saida.as_object_mut() {
        obj.insert("tokens_ciclo".into(), serde_json::json!(tokens_ciclo));
        obj.insert("resumo".into(), serde_json::json!(resumo));
    }

    let _ = est
        .mudar(|e| {
            validar_projeto(e, alvo_pid)?;
            let (cfg, _, _) = alvo_mut(e, alvo_pid);
            cfg.ultimo_ciclo_em = agora();
            cfg.ultimo_resumo = resumo.clone();
            Ok(())
        })
        .await;

    Ok(saida)
}

/// Inicia o agendador em segundo plano do núcleo `.lua` (no máximo uma vez por `Estacao`).
pub(crate) fn iniciar_scheduler_kernel(state: Arc<WebState>) {
    if state.runtime.is_none() {
        return;
    }
    let est = estacao(&state);
    if est
        .scheduler_iniciado
        .compare_exchange(
            false,
            true,
            std::sync::atomic::Ordering::SeqCst,
            std::sync::atomic::Ordering::SeqCst,
        )
        .is_err()
    {
        return;
    }
    tokio::spawn(async move {
        // Pequena folga inicial para não competir com o bootstrap da subida do servidor.
        tokio::time::sleep(Duration::from_secs(20)).await;
        loop {
            let devido = |cfg: &KernelConfig| {
                cfg.ativo
                    && cfg.aguardando_confirmacao.is_empty()
                    && agora().saturating_sub(cfg.ultimo_ciclo_em)
                        >= cfg.intervalo_seg.max(60) as i64
            };
            if devido(&est.estado.lock().await.kernel_config) {
                // Os scripts de projeto são agendados separadamente, cada um com seu intervalo.
                let opcoes = OpcoesCicloKernel {
                    max_otimizacoes: Some(0),
                    ..Default::default()
                };
                let _ = executar_ciclo_kernel(Arc::clone(&state), opcoes).await;
            }
            let projetos: Vec<_> = est
                .estado
                .lock()
                .await
                .projetos
                .iter()
                .filter(|p| !eh_conversa(p) && devido(&p.nucleo))
                .map(|p| p.id.clone())
                .collect();
            for projeto_id in projetos {
                let opcoes = OpcoesCicloKernel {
                    projeto_id,
                    ..Default::default()
                };
                let _ = executar_ciclo_kernel(Arc::clone(&state), opcoes).await;
            }
            tokio::time::sleep(Duration::from_secs(60)).await;
        }
    });
}

/// `GET /estacao/api/kernel`: estado do núcleo `.lua`, LLM ativa, trocas e relatórios (global ou de um projeto).
pub(crate) async fn api_kernel_estado(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Query(q): Query<KernelQuery>,
) -> Response {
    if let Err(r) = autorizar(&i18n, &state, level, &headers).await {
        return r;
    }
    iniciar_scheduler_kernel(Arc::clone(&state));
    let pid_opt = q
        .projeto
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let est = estacao(&state);
    let snapshot = {
        let mut g = est.estado.lock().await;
        if let Err(e) = validar_projeto(&g, pid_opt) {
            return (StatusCode::NOT_FOUND, e).into_response();
        }
        normalizar_dia_orcamento(alvo_mut(&mut g, pid_opt).0);
        g.clone()
    };
    let candidatos = listar_candidatos_llm(&state, &snapshot, pid_opt, true).await;
    let (script_lua, customizado) = carregar_script_lua(&est, pid_opt);
    let cfg = alvo_ref(&snapshot, pid_opt).0.clone();
    let (trocas_llm, relatorios, objetivo_inicial) = if let Some(pid) = pid_opt
        && let Some(p) = snapshot.projeto(pid)
    {
        let rels: Vec<_> = snapshot
            .kernel_relatorios
            .iter()
            .filter(|r| r.projeto_id == pid)
            .cloned()
            .collect();
        (p.llm_trocas.clone(), rels, p.objetivo_inicial.clone())
    } else {
        (
            snapshot.llm_trocas.clone(),
            snapshot.kernel_relatorios.clone(),
            String::new(),
        )
    };

    Json(serde_json::json!({
        "projeto_id": pid_opt.unwrap_or(""),
        "objetivo_inicial": objetivo_inicial,
        "config": cfg,
        "candidatos_llm": candidatos,
        "trocas_llm": trocas_llm,
        "relatorios": relatorios,
        "script_lua": script_lua,
        "script_customizado": customizado,
    }))
    .into_response()
}

/// `POST /estacao/api/kernel/executar`: dispara imediatamente um ciclo autônomo do `kernel.lua`.
pub(crate) async fn api_kernel_executar(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    payload: Option<Json<OpcoesCicloKernel>>,
) -> Response {
    if let Err(r) = autorizar(&i18n, &state, level, &headers).await {
        return r;
    }
    let opcoes = payload.map(|Json(p)| p).unwrap_or_default();
    match executar_ciclo_kernel(Arc::clone(&state), opcoes).await {
        Ok(res) => Json(res).into_response(),
        Err(erro) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "ok": false, "erro": erro })),
        )
            .into_response(),
    }
}

/// `POST /estacao/api/kernel/config`: atualiza parâmetros do núcleo, LLM ativa, orçamento ou script `.lua` (global ou de um projeto).
pub(crate) async fn api_kernel_config(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
    Json(req): Json<KernelConfigUpdate>,
) -> Response {
    if let Err(r) = autorizar(&i18n, &state, level, &headers).await {
        return r;
    }
    let pid_opt = req
        .projeto_id
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let est = estacao(&state);
    let snapshot = est.estado.lock().await.clone();
    if let Err(e) = validar_projeto(&snapshot, pid_opt) {
        return (StatusCode::NOT_FOUND, e).into_response();
    }
    let arq_lua = caminho_script_lua(&est, pid_opt);

    if req.restaurar_padrao {
        if let Err(e) = std::fs::remove_file(&arq_lua)
            && e.kind() != std::io::ErrorKind::NotFound
        {
            return (StatusCode::INTERNAL_SERVER_ERROR, e.to_string()).into_response();
        }
    } else if let Some(script) = &req.script_lua {
        let stdlib =
            StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
        let lua = match Lua::new_with(stdlib, LuaOptions::default()) {
            Ok(l) => l,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Erro VM Lua: {e}"),
                )
                    .into_response();
            }
        };
        if let Err(e) = lua.load(script).into_function() {
            return (StatusCode::BAD_REQUEST, format!("Script Lua inválido: {e}")).into_response();
        }
        if let Err(e) = ai_memory_wiki::write_atomic(&arq_lua, script.as_bytes()) {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar kernel.lua: {e}"),
            )
                .into_response();
        }
    }

    let candidatos = listar_candidatos_llm(&state, &snapshot, pid_opt, true).await;

    let res = est
        .mudar(|e| {
            validar_projeto(e, pid_opt)?;
            if let Some(pid) = pid_opt
                && let Some(obj) = &req.objetivo_inicial
                && let Some(p) = e.projetos.iter_mut().find(|p| p.id == pid)
            {
                p.objetivo_inicial = obj.trim().to_owned();
            }
            let (cfg, _, _) = alvo_mut(e, pid_opt);
            normalizar_dia_orcamento(cfg);
            if let Some(a) = req.ativo {
                cfg.ativo = a;
            }
            if let Some(seg) = req.intervalo_seg {
                cfg.intervalo_seg = seg.clamp(60, 86_400);
            }
            if let Some(oc) = req.orcamento_tokens_ciclo {
                cfg.orcamento_tokens_ciclo = oc.clamp(1_000, 2_000_000);
            }
            if let Some(od) = req.orcamento_tokens_dia {
                cfg.orcamento_tokens_dia = od.clamp(5_000, 10_000_000);
            }
            if let Some(chave) = &req.llm_ativa_chave
                && !chave.trim().is_empty()
                && let Some(cand) = candidatos.iter().find(|c| c.modelo.chave == chave.trim())
            {
                cfg.llm_ativa = Some(cand.modelo.clone());
            }
            Ok(cfg.clone())
        })
        .await;

    match res {
        Ok(cfg) => {
            let (script_lua, script_customizado) = carregar_script_lua(&est, pid_opt);
            Json(serde_json::json!({
                "ok": true,
                "config": cfg,
                "script_lua": script_lua,
                "script_customizado": script_customizado,
            }))
            .into_response()
        }
        Err(e) => (StatusCode::INTERNAL_SERVER_ERROR, e).into_response(),
    }
}
