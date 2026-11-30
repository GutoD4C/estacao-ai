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
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use mlua::{Lua, LuaOptions, LuaSerdeExt, StdLib, Value as LuaValue};
use serde::{Deserialize, Serialize};

use super::estado::{Estacao, agora, estacao};
use super::http::autorizar;
use super::kernel_autonomo::{
    DiagnosticoRepeticoes, detectar_repeticoes_projeto, montar_snapshot_contextos,
    otimizar_projeto_autonomo,
};
use super::llm_geral::{
    calibrar_e_auto_substituir, listar_candidatos_llm, normalizar_dia_orcamento,
};
use super::unificacao::{
    PlanoUnificacao, executar_unificacao_fisica, planejar_unificacao_projetos,
    registrar_pagina_wiki, slugificar,
};
use crate::state::WebState;

pub(crate) const DEFAULT_KERNEL_LUA: &str = include_str!("lua/kernel.lua");
const MAX_MEMORIA_LUA_BYTES: usize = 16 * 1024 * 1024;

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
    pub script_lua: Option<String>,
    #[serde(default)]
    pub restaurar_padrao: bool,
}

fn caminho_script_lua(est: &Estacao) -> PathBuf {
    est.dir.join("kernel.lua")
}

/// Lê `<data_dir>/estacao/kernel.lua` se existir e não for vazio, ou devolve o kernel embutido.
pub(crate) fn carregar_script_lua(est: &Estacao) -> (String, bool) {
    let arq = caminho_script_lua(est);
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
    let (codigo_lua, _customizado) = carregar_script_lua(&est);

    let gasto_ciclo = Arc::new(tokio::sync::Mutex::new(0u64));
    let logs = Arc::new(Mutex::new(Vec::<String>::new()));

    // VM Lua isolada sem `io`, `os`, `package` ou `debug`.
    let stdlib = StdLib::TABLE | StdLib::STRING | StdLib::MATH | StdLib::UTF8 | StdLib::COROUTINE;
    let lua = Lua::new_with(stdlib, LuaOptions::default())
        .map_err(|e| format!("Falha ao iniciar VM Lua 5.4: {e}"))?;
    let _ = lua.set_memory_limit(MAX_MEMORIA_LUA_BYTES);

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

    // estacao.calibrar_llm_geral(forcar_benchmark)
    {
        let st = Arc::clone(&state);
        let gasto = Arc::clone(&gasto_ciclo);
        let f = lua
            .create_async_function(move |lua, forcar: Option<bool>| {
                let st = Arc::clone(&st);
                let gasto = Arc::clone(&gasto);
                async move {
                    let mut g = gasto.lock().await;
                    let res =
                        calibrar_e_auto_substituir(&st, forcar.unwrap_or(false), &mut g).await;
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
        let f = lua
            .create_async_function(move |lua, ()| {
                let st = Arc::clone(&st);
                async move {
                    let snap = montar_snapshot_contextos(&st).await;
                    json_para_lua(&lua, &snap)
                }
            })
            .map_err(|e| e.to_string())?;
        tbl.set("listar_contextos", f).map_err(|e| e.to_string())?;
    }

    // estacao.planejar_unificacao()
    {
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
    {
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
        let f = lua
            .create_async_function(move |lua, projeto_id: String| {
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
        let f = lua
            .create_async_function(move |lua, (projeto_id, diag_val): (String, LuaValue)| {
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
            e.kernel_config.ultimo_ciclo_em = agora();
            e.kernel_config.ultimo_resumo = resumo.clone();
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
            let (ativo, intervalo, ultimo) = {
                let est = estacao(&state);
                let g = est.estado.lock().await;
                (
                    g.kernel_config.ativo,
                    g.kernel_config.intervalo_seg.max(60),
                    g.kernel_config.ultimo_ciclo_em,
                )
            };
            if ativo && (agora() - ultimo) >= intervalo as i64 {
                let _ =
                    executar_ciclo_kernel(Arc::clone(&state), OpcoesCicloKernel::default()).await;
            }
            tokio::time::sleep(Duration::from_secs(intervalo.min(120))).await;
        }
    });
}

/// `GET /estacao/api/kernel`: estado completo do núcleo `.lua`, LLM Geral, trocas e relatórios.
pub(crate) async fn api_kernel_estado(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = autorizar(&i18n, &state, level, &headers).await {
        return r;
    }
    iniciar_scheduler_kernel(Arc::clone(&state));
    let est = estacao(&state);
    let snapshot = {
        let mut g = est.estado.lock().await;
        normalizar_dia_orcamento(&mut g.kernel_config);
        g.clone()
    };
    let candidatos = listar_candidatos_llm(&state, &snapshot, true).await;
    let (script_lua, customizado) = carregar_script_lua(&est);

    Json(serde_json::json!({
        "config": snapshot.kernel_config,
        "candidatos_llm": candidatos,
        "trocas_llm": snapshot.llm_trocas,
        "relatorios": snapshot.kernel_relatorios,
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

/// `POST /estacao/api/kernel/config`: atualiza parâmetros do núcleo, LLM ativa, orçamento ou script `.lua`.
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
    let est = estacao(&state);

    if req.restaurar_padrao {
        let _ = std::fs::remove_file(caminho_script_lua(&est));
    } else if let Some(script) = &req.script_lua {
        // Valida sintaxe Lua antes de gravar em disco.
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
        if let Err(e) = std::fs::create_dir_all(&est.dir)
            .and_then(|_| std::fs::write(caminho_script_lua(&est), script))
        {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Falha ao salvar kernel.lua: {e}"),
            )
                .into_response();
        }
    }

    let snapshot = est.estado.lock().await.clone();
    let candidatos = listar_candidatos_llm(&state, &snapshot, true).await;

    let res = est
        .mudar(|e| {
            normalizar_dia_orcamento(&mut e.kernel_config);
            if let Some(a) = req.ativo {
                e.kernel_config.ativo = a;
            }
            if let Some(seg) = req.intervalo_seg {
                e.kernel_config.intervalo_seg = seg.clamp(60, 86_400);
            }
            if let Some(oc) = req.orcamento_tokens_ciclo {
                e.kernel_config.orcamento_tokens_ciclo = oc.clamp(1_000, 2_000_000);
            }
            if let Some(od) = req.orcamento_tokens_dia {
                e.kernel_config.orcamento_tokens_dia = od.clamp(5_000, 10_000_000);
            }
            if let Some(chave) = &req.llm_ativa_chave
                && !chave.trim().is_empty()
                && let Some(cand) = candidatos.iter().find(|c| c.modelo.chave == chave.trim())
            {
                e.kernel_config.llm_ativa = Some(cand.modelo.clone());
            }
            Ok(e.kernel_config.clone())
        })
        .await;

    match res {
        Ok(cfg) => {
            let (script_lua, script_customizado) = carregar_script_lua(&est);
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
