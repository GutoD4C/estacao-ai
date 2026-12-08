use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use ai_memory_core::{ActorContext, PagePath, Tier, UserId};
use ai_memory_store::{
    AutoImproveProposalOperation, Compaction, NewAutoImproveProposal, PurgeMode,
    ScopeResolutionError, StageAutoImproveRun, StoreError,
};
use ai_memory_wiki::{AdmissionContext, AdmissionOp, WritePageRequest};
use axum::Json;
use axum::extract::{Path as UrlPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::estado::{
    Agente, Estacao, Estado, Mensagem, Projeto, Tarefa, agora, eh_conversa, estacao, papel,
};
use super::http::autorizar;
use super::processo::expandir_home;
use crate::state::WebState;

/// Caracteres por mensagem do histórico no prompt (CLIs com `"$(cat)"` têm limite de argumento).
pub(super) const MAX_HISTORICO: usize = 3_000;
const ESCOPO_GLOBAL: &str = "default/_global";
const FORMATO_PACOTE_MEMORIA: &str = "estacao-ai-memoria-v1";

pub(super) fn parse_escopo(escopo: &str) -> Result<(&str, &str), String> {
    let limpo = escopo.trim();
    let Some((ws, proj)) = limpo.split_once('/') else {
        return Err("Escopo de memória inválido (esperado workspace/projeto).".into());
    };
    if ws.is_empty()
        || proj.is_empty()
        || proj.contains('/')
        || ws.contains(['\n', '\r', '\0', '\\', '"'])
        || proj.contains(['\n', '\r', '\0', '\\', '"'])
        || ws == "."
        || ws == ".."
        || proj == "."
        || proj == ".."
    {
        return Err("Escopo de memória inválido.".into());
    }
    Ok((ws, proj))
}

fn slug_seguro(texto: &str, max_len: usize) -> String {
    let mut out = String::new();
    let mut ultimo_traco = false;
    for ch in texto.chars() {
        let mapped = match ch {
            'á' | 'à' | 'â' | 'ã' | 'Á' | 'À' | 'Â' | 'Ã' => 'a',
            'é' | 'è' | 'ê' | 'É' | 'È' | 'Ê' => 'e',
            'í' | 'ì' | 'î' | 'Í' | 'Ì' | 'Î' => 'i',
            'ó' | 'ò' | 'ô' | 'õ' | 'Ó' | 'Ò' | 'Ô' | 'Õ' => 'o',
            'ú' | 'ù' | 'û' | 'Ú' | 'Ù' | 'Û' => 'u',
            'ç' | 'Ç' => 'c',
            c if c.is_ascii_alphanumeric() => c.to_ascii_lowercase(),
            _ => '-',
        };
        if mapped == '-' {
            if !out.is_empty() && !ultimo_traco {
                out.push('-');
                ultimo_traco = true;
            }
        } else {
            out.push(mapped);
            ultimo_traco = false;
        }
        if out.len() >= max_len {
            break;
        }
    }
    out.trim_matches('-').to_owned()
}

fn ler_escopo_marker_pasta(pasta: &str) -> Option<(String, String)> {
    let dir = expandir_home(pasta.trim());
    let marker = dir.join(".estacao-ai.toml");
    let texto = std::fs::read_to_string(marker).ok()?;
    let mut ws = None;
    let mut proj = None;
    for linha in texto.lines() {
        let l = linha.trim();
        if let Some((k, v)) = l.split_once('=') {
            let chave = k.trim();
            let valor = v.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if chave == "workspace" && !valor.is_empty() {
                ws = Some(valor.to_owned());
            } else if chave == "project" && !valor.is_empty() {
                proj = Some(valor.to_owned());
            }
        }
    }
    match (ws, proj) {
        (Some(w), Some(p)) => Some((w, p)),
        _ => None,
    }
}

/// Resolve o escopo `(workspace, project)` para uma pasta de projeto:
/// 1) `projeto.memoria` explícito;
/// 2) `.estacao-ai.toml` dentro da pasta;
/// 3) `default/<slug-da-pasta-ou-nome>` quando há uma pasta definida.
pub(super) fn resolver_escopo_pasta(p: &Projeto, pasta: &str) -> Option<(String, String)> {
    if let Ok((ws, proj)) = parse_escopo(&p.memoria) {
        return Some((ws.to_owned(), proj.to_owned()));
    }
    let pasta_limpa = pasta.trim();
    if pasta_limpa.is_empty() {
        return None;
    }
    if let Some(escopo) = ler_escopo_marker_pasta(pasta_limpa) {
        return Some(escopo);
    }
    let base = expandir_home(pasta_limpa)
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| slug_seguro(s, 64))
        .filter(|s| !s.is_empty())
        .or_else(|| {
            let s = slug_seguro(&p.nome, 64);
            (!s.is_empty()).then_some(s)
        })?;
    Some(("default".to_owned(), base))
}

/// Extrai regras específicas do projeto emitidas pela LLM no formato:
/// `REGRA_PROJETO: <Título curto> | <Descrição da regra>`
pub(super) fn extrair_regras_projeto(texto: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut vistos = HashSet::new();
    for linha in texto.lines() {
        let mut l = linha.trim();
        for pref in ["- ", "* ", "• "] {
            if let Some(rest) = l.strip_prefix(pref) {
                l = rest.trim();
                break;
            }
        }
        let Some(resto) = l
            .strip_prefix("REGRA_PROJETO:")
            .or_else(|| l.strip_prefix("regra_projeto:"))
            .or_else(|| l.strip_prefix("Regra_Projeto:"))
        else {
            continue;
        };
        let conteudo = resto.trim();
        if conteudo.is_empty() {
            continue;
        }
        let (titulo, descricao) = match conteudo.split_once('|') {
            Some((t, d)) => {
                let t = t.trim().trim_matches('`').trim();
                let d = d.trim();
                if t.is_empty() || d.is_empty() {
                    continue;
                }
                (t.to_owned(), d.to_owned())
            }
            None => {
                let t = resumir_corpo(conteudo, 72);
                (t, conteudo.to_owned())
            }
        };
        let chave = slug_seguro(&titulo, 64);
        if chave.is_empty() || !vistos.insert(chave) {
            continue;
        }
        out.push((titulo, descricao));
        if out.len() >= 20 {
            break;
        }
    }
    out
}

/// Sempre que uma LLM acessa uma pasta de projeto, grava o registro completo da
/// interação no `ai-memory` daquele projeto e promove qualquer regra marcada com
/// `REGRA_PROJETO:` para `_rules/<slug>.md` (aparecendo como nó `Regra` no Grafo).
#[allow(clippy::too_many_arguments, clippy::disallowed_methods)]
pub(super) async fn registrar_acesso_projeto_na_memoria(
    wiki: &ai_memory_wiki::Wiki,
    est: &Arc<Estacao>,
    projeto_id: &str,
    agente: &Agente,
    pasta: &str,
    mensagem_id: &str,
    objetivo: &str,
    resposta: &str,
) {
    let pasta_limpa = pasta.trim();
    if pasta_limpa.is_empty() || resposta.trim().is_empty() {
        return;
    }
    let projeto_opt = {
        let e = est.estado.lock().await;
        e.projeto(projeto_id).cloned()
    };
    let Some(projeto) = projeto_opt else {
        return;
    };
    if eh_conversa(&projeto) {
        return;
    }
    let Some((ws, proj)) = resolver_escopo_pasta(&projeto, pasta_limpa) else {
        return;
    };

    // Vincula automaticamente o escopo de memória ao projeto se ainda estava vazio.
    if projeto.memoria.trim().is_empty() {
        let escopo_novo = format!("{ws}/{proj}");
        let pid = projeto.id.clone();
        let _ = est
            .mudar(move |e| {
                if let Some(p) = e.projetos.iter_mut().find(|x| x.id == pid)
                    && p.memoria.trim().is_empty()
                {
                    p.memoria = escopo_novo;
                }
                Ok(())
            })
            .await;
    }

    let Ok(ws_id) = wiki.writer().get_or_create_workspace(&ws).await else {
        return;
    };
    let Ok((proj_id, _)) = wiki
        .writer()
        .get_or_create_project_as(ws_id, &proj, Some(pasta_limpa.to_owned()), None)
        .await
    else {
        return;
    };

    let actor = ActorContext::anonymous();
    let sessao_slug = slug_seguro(mensagem_id, 48);
    let sessao_path_str = format!(
        "sessions/estacao-{}.md",
        if sessao_slug.is_empty() {
            "execucao"
        } else {
            &sessao_slug
        }
    );
    let Ok(sessao_path) = PagePath::new(&sessao_path_str) else {
        return;
    };

    let regras = extrair_regras_projeto(resposta);
    let mut requests = Vec::with_capacity(1 + regras.len());

    // 1. Registro completo do acesso da LLM à pasta do projeto.
    let mut tags_sessao = vec!["estacao-ai".to_owned(), "acesso-projeto".to_owned()];
    if !agente.fornecedor.trim().is_empty() {
        tags_sessao.push(agente.fornecedor.trim().to_owned());
    }
    let titulo_sessao = format!("Acesso {} · {}", agente.nome, resumir_corpo(objetivo, 64));
    let mut corpo_sessao = format!(
        "# {titulo_sessao}\n\n\
         - **Projeto:** {}\n\
         - **Pasta:** `{}`\n\
         - **Agente:** {} ({})\n\n\
         ## Pedido / Objetivo\n{}\n\n\
         ## Resposta registrada\n{}\n",
        projeto.nome,
        pasta_limpa,
        agente.nome,
        if agente.modelo.is_empty() {
            "padrão"
        } else {
            &agente.modelo
        },
        resumir_corpo(objetivo, 2000),
        resposta.trim()
    );
    if !regras.is_empty() {
        corpo_sessao.push_str("\n## Regras registradas no Grafo\n");
        for (titulo, _) in &regras {
            let rslug = slug_seguro(titulo, 64);
            if !rslug.is_empty() {
                corpo_sessao.push_str(&format!("- [[_rules/{rslug}]] — {titulo}\n"));
            }
        }
    }
    let fm_sessao = serde_json::json!({
        "title": titulo_sessao,
        "kind": "session",
        "tier": "episodic",
        "tags": tags_sessao,
        "pasta": pasta_limpa,
        "agente": agente.nome,
    });
    requests.push(WritePageRequest {
        workspace_id: ws_id,
        project_id: proj_id,
        path: sessao_path,
        frontmatter: fm_sessao,
        body: corpo_sessao,
        tier: Tier::Episodic,
        pinned: false,
        title: Some(titulo_sessao),
        admission_ctx: None,
        author_id: None,
        evidence: Vec::new(),
        actor: actor.clone(),
    });

    // 2. Cada regra importante identificada para o projeto vira nó `_rules/<slug>.md` no Grafo.
    for (titulo, descricao) in regras {
        let rslug = slug_seguro(&titulo, 64);
        if rslug.is_empty() {
            continue;
        }
        let Ok(regra_path) = PagePath::new(format!("_rules/{rslug}.md")) else {
            continue;
        };
        let corpo_regra = format!(
            "# {titulo}\n\n\
             {descricao}\n\n\
             ---\n\
             - **Projeto:** {}\n\
             - **Pasta:** `{}`\n\
             - **Identificada por:** {}\n\
             - **Origem:** [[{}]]\n",
            projeto.nome,
            pasta_limpa,
            agente.nome,
            sessao_path_str.trim_end_matches(".md"),
        );
        let fm_regra = serde_json::json!({
            "title": titulo,
            "kind": "rule",
            "tier": "procedural",
            "tags": ["estacao-ai", "regra-projeto"],
            "pasta": pasta_limpa,
            "agente": agente.nome,
        });
        requests.push(WritePageRequest {
            workspace_id: ws_id,
            project_id: proj_id,
            path: regra_path,
            frontmatter: fm_regra,
            body: corpo_regra,
            tier: Tier::Procedural,
            pinned: true,
            title: Some(titulo),
            admission_ctx: None,
            author_id: None,
            evidence: Vec::new(),
            actor: actor.clone(),
        });
    }

    if let Err(e) = wiki.apply_batch(requests).await {
        tracing::warn!(error = %e, escopo = %format!("{ws}/{proj}"), "Falha ao gravar acesso/regras do projeto na memória");
    }
}

pub(super) async fn vincular_pasta(est: Arc<Estacao>, projeto_id: &str) -> Result<(), String> {
    let p = {
        let e = est.estado.lock().await;
        e.projeto(projeto_id)
            .cloned()
            .ok_or("Projeto inexistente.")?
    };
    let pasta_txt = p.pasta.trim();
    if pasta_txt.is_empty() {
        return Err("Configure a pasta do projeto antes de gravar o .estacao-ai.toml.".into());
    }
    let (ws, proj) = parse_escopo(&p.memoria)
        .map_err(|_| "Selecione uma memória ligada (workspace/projeto) primeiro.".to_owned())?;
    let pasta = expandir_home(pasta_txt);
    if !pasta.is_dir() {
        return Err(format!("Pasta não encontrada: {}", pasta.display()));
    }
    let conteudo = format!("workspace = \"{ws}\"\nproject = \"{proj}\"\n");
    tokio::fs::write(pasta.join(".estacao-ai.toml"), conteudo)
        .await
        .map_err(|e| format!("Não consegui gravar .estacao-ai.toml: {e}"))
}

#[derive(Clone, Serialize, Default)]
pub(super) struct PaginaMemoria {
    pub(super) path: String,
    pub(super) title: String,
    pub(super) tier: String,
    pub(super) pinned: bool,
    pub(super) resumo: String,
    pub(super) updated_at: i64,
}

#[derive(Clone, Serialize)]
struct SessaoMemoria {
    id: String,
    agent_kind: String,
    started_at: i64,
    ended: bool,
}

#[derive(Default)]
pub(super) struct MemoriaPrompt {
    pub(super) globais: Vec<PaginaMemoria>,
    pub(super) projeto: Vec<PaginaMemoria>,
}

#[derive(Serialize)]
struct ContextoProjetoResposta {
    escopo: String,
    tem_toml: bool,
    paginas_globais: Vec<PaginaMemoria>,
    paginas_projeto: Vec<PaginaMemoria>,
    sessoes_recentes: Vec<SessaoMemoria>,
}

pub(super) fn resumir_corpo(corpo: &str, max_chars: usize) -> String {
    let limpo = corpo.trim();
    if limpo.is_empty() {
        return String::new();
    }
    let mut out = String::new();
    for ch in limpo.chars().take(max_chars) {
        out.push(ch);
    }
    if limpo.chars().count() > max_chars {
        out.push('…');
    }
    out
}

async fn ler_paginas_escopo(
    state: &WebState,
    viewer: Option<ai_memory_core::UserId>,
    ws: &str,
    proj: &str,
    limite: usize,
) -> (Vec<PaginaMemoria>, Vec<SessaoMemoria>) {
    let Ok(escopo) = crate::routes::resolve_read_scope(state, viewer, ws, proj).await else {
        return (Vec::new(), Vec::new());
    };
    let (w, p) = (escopo.workspace_id, escopo.project_id);
    let paginas = state
        .reader
        .with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT path, COALESCE(title, path), tier, pinned, COALESCE(body, ''), updated_at \
                 FROM pages \
                 WHERE workspace_id=?1 AND project_id=?2 AND is_latest=1 \
                 ORDER BY (CASE \
                     WHEN path LIKE '_rules/%' THEN 0 \
                     WHEN pinned=1 THEN 1 \
                     WHEN path LIKE 'decisions/%' OR path LIKE 'gotchas/%' THEN 2 \
                     ELSE 3 END), updated_at DESC \
                 LIMIT ?3",
            )?;
            let linhas = stmt.query_map(
                rusqlite::params![w.as_bytes(), p.as_bytes(), limite as i64],
                |r| {
                    let body: String = r.get(4)?;
                    Ok(PaginaMemoria {
                        path: r.get(0)?,
                        title: r.get(1)?,
                        tier: r.get(2)?,
                        pinned: r.get::<_, i64>(3)? != 0,
                        resumo: resumir_corpo(&body, 420),
                        updated_at: r.get(5)?,
                    })
                },
            )?;
            Ok(linhas.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
        .unwrap_or_default();

    let sessoes = state
        .reader
        .with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT LOWER(HEX(id)), agent_kind, started_at, ended_at IS NOT NULL \
                 FROM sessions \
                 WHERE workspace_id=?1 AND project_id=?2 \
                 ORDER BY started_at DESC LIMIT 6",
            )?;
            let linhas = stmt.query_map(rusqlite::params![w.as_bytes(), p.as_bytes()], |r| {
                Ok(SessaoMemoria {
                    id: r.get(0)?,
                    agent_kind: r.get(1)?,
                    started_at: r.get(2)?,
                    ended: r.get::<_, i64>(3)? != 0,
                })
            })?;
            Ok(linhas.collect::<rusqlite::Result<Vec<_>>>()?)
        })
        .await
        .unwrap_or_default();

    (paginas, sessoes)
}

/// Páginas relevantes da memória global (`default/_global`) e do projeto ligado.
pub(super) async fn memoria_do_projeto(
    state: &WebState,
    est: &Estacao,
    projeto: &str,
) -> MemoriaPrompt {
    let alvo = {
        let e = est.estado.lock().await;
        e.projeto(projeto)
            .map(|p| p.memoria.clone())
            .unwrap_or_default()
    };
    let (globais, _) = ler_paginas_escopo(state, None, "default", "_global", 6).await;
    let projeto = match alvo.split_once('/') {
        Some((ws, proj)) => ler_paginas_escopo(state, None, ws, proj, 16).await.0,
        None => Vec::new(),
    };
    MemoriaPrompt { globais, projeto }
}

pub(crate) async fn api_contexto(
    State(state): State<Arc<WebState>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
    UrlPath(id): UrlPath<String>,
) -> Response {
    let projeto = {
        let est = estacao(&state);
        let e = est.estado.lock().await;
        e.projeto(&id).cloned()
    };
    let Some(p) = projeto else {
        return (StatusCode::NOT_FOUND, "Projeto não encontrado.").into_response();
    };
    let uid = viewer.map(|v| v.0.user());
    let (paginas_globais, _) = ler_paginas_escopo(&state, uid, "default", "_global", 10).await;
    let (paginas_projeto, sessoes_recentes) = match p.memoria.split_once('/') {
        Some((ws, proj)) => ler_paginas_escopo(&state, uid, ws, proj, 24).await,
        None => (Vec::new(), Vec::new()),
    };
    let tem_toml = !p.pasta.trim().is_empty()
        && expandir_home(p.pasta.trim())
            .join(".estacao-ai.toml")
            .is_file();
    Json(ContextoProjetoResposta {
        escopo: p.memoria,
        tem_toml,
        paginas_globais,
        paginas_projeto,
        sessoes_recentes,
    })
    .into_response()
}

fn formatar_paginas_memoria(paginas: &[PaginaMemoria], limite_com_corpo: usize) -> String {
    let mut out = String::new();
    for (idx, pg) in paginas.iter().enumerate() {
        let destaque = pg.pinned
            || pg.path.starts_with("_rules/")
            || pg.path.starts_with("decisions/")
            || pg.path.starts_with("gotchas/");
        if idx < limite_com_corpo && destaque && !pg.resumo.is_empty() {
            out += &format!(
                "- **{}** (`{}`):\n  {}\n",
                pg.title,
                pg.path,
                pg.resumo.replace('\n', "\n  ")
            );
        } else {
            out += &format!("- {} (`{}`)\n", pg.title, pg.path);
        }
    }
    out
}

pub(super) fn montar_prompt(
    e: &Estado,
    p: &Projeto,
    agente: &Agente,
    canal: &str,
    memoria: &MemoriaPrompt,
    tarefa: Option<&Tarefa>,
    pedido: Option<&str>,
) -> String {
    let nomes: HashMap<&str, &str> = e
        .agentes
        .iter()
        .map(|a| (a.id.as_str(), a.nome.as_str()))
        .collect();
    let nome = |id: &str| match id {
        "voce" => "Operador".to_owned(),
        outro => nomes
            .get(outro)
            .map_or_else(|| outro.to_owned(), |n| (*n).to_owned()),
    };
    let meu_papel = papel(&agente.funcao);
    let equipe: Vec<String> = p
        .agentes
        .iter()
        .map(|id| match e.agente(id).and_then(|a| papel(&a.funcao)) {
            Some(pp) => format!("{} ({})", nome(id), pp.nome),
            None => nome(id),
        })
        .collect();
    let conversa: Vec<&Mensagem> = e
        .mensagens
        .iter()
        .filter(|m| m.projeto == p.id && m.canal == canal && m.estado != "pensando")
        .collect();
    let inicio = conversa.len().saturating_sub(20);
    let minha_avaliacao = e
        .avaliacoes
        .iter()
        .rev()
        .find(|av| av.projeto == p.id && av.agente_id == agente.id);
    let fecho = |s: &mut String| {
        if let Some(av) = minha_avaliacao {
            *s += &format!(
                "\n## Sua Pontuação Interna do Mediador (use para melhorar agora)\nMédia recente: {:.1}/10 (Clareza {}/10 · Fundamentação {}/10 · Colaboração {}/10)\n",
                av.media, av.nota_clareza, av.nota_fundamentacao, av.nota_colaboracao
            );
            if !av.pontos_fortes.is_empty() {
                *s += &format!("- Pontos fortes: {}\n", av.pontos_fortes);
            }
            if !av.melhorar.is_empty() {
                *s += &format!("- O que melhorar nesta resposta: {}\n", av.melhorar);
            }
        }
        if let Some(pd) = pedido {
            *s += &format!("\n## Pedido agora\n{pd}\n");
        }
        *s += "\nResponda à mensagem mais recente dirigida a você (do Operador ou de outro participante), em português, de forma direta.\n";
    };
    // Sessões da aba Chat ou papéis de conversa: prompt conversacional sem quadro de tarefas.
    if eh_conversa(p) || meu_papel.is_some_and(|pp| pp.grupo == "chat") {
        let mut s = format!(
            "Você é {} (modelo {}), participante da conversa \"{}\" na Estação-ai.\nParticipantes: {}.\n",
            agente.nome,
            if agente.modelo.is_empty() {
                "padrão"
            } else {
                &agente.modelo
            },
            p.nome,
            equipe.join(", "),
        );
        if !p.descricao.trim().is_empty() {
            s += &format!("Assunto da conversa: {}\n", p.descricao.trim());
        }
        if let Some(pp) = meu_papel {
            if pp.grupo == "chat" {
                s += &format!("\n## Como você age ({})\n{}\n", pp.nome, pp.instrucoes);
            } else {
                s += &format!(
                    "\n## Perfil\nSeu papel habitual é {}; nesta sessão de Chat você está apenas conversando sobre o assunto acima (não altere arquivos nem execute tarefas de repositório, apenas responda e converse).\n",
                    pp.nome
                );
            }
        }
        if !agente.papel.trim().is_empty() {
            s += &format!("Especialidade: {}\n", agente.papel.trim());
        }
        if !e.contexto_global.trim().is_empty() {
            s += &format!("\n## Contexto global\n{}\n", e.contexto_global.trim());
        }
        if !p.contexto.trim().is_empty() {
            s += &format!("\n## Instruções desta conversa\n{}\n", p.contexto.trim());
        }
        s += "\n## Ambiente 3D (Chalé da Estação)\nVocê e os demais participantes estão presentes fisicamente no Chalé 3D como robôs com tela facial expressiva, com área interna (Lareira/Roda Central, Balcão de Café, Lounge, Mesa de Trabalho, Biblioteca) e área externa (Varanda/Deck, Fogueira Externa, Gazebo/Jardim). Quando o Operador pedir para ir a algum desses locais ou se aproximar, confirme naturalmente que está indo e interagindo com o espaço.\n";
        s += "\n## Conversa (mais recentes por último)\n";
        for m in &conversa[inicio..] {
            s += &format!(
                "{}: {}\n",
                nome(&m.autor),
                resumir_corpo(&m.texto, MAX_HISTORICO)
            );
        }
        fecho(&mut s);
        return s;
    }
    let mut s = format!(
        "Você é {} (modelo {}{}), um dos modelos de IA da Estação-ai no projeto \"{}\".\n",
        agente.nome,
        if agente.modelo.is_empty() {
            "padrão"
        } else {
            &agente.modelo
        },
        if agente.papel.trim().is_empty() {
            String::new()
        } else {
            format!(", especialidade: {}", agente.papel.trim())
        },
        p.nome
    );
    if let Some(pp) = meu_papel {
        s += &format!("\n## Seu papel: {}\n{}\n\n", pp.nome, pp.instrucoes);
    }
    if !p.descricao.is_empty() {
        s += &format!("Descrição do projeto: {}\n", p.descricao);
    }
    s += &format!("Equipe do projeto: {}.\n", equipe.join(", "));
    if !e.contexto_global.trim().is_empty() {
        s += &format!("\n## Contexto global\n{}\n", e.contexto_global.trim());
    }
    if !memoria.globais.is_empty() {
        s += "\n## Regras e preferências globais\n";
        s += &formatar_paginas_memoria(&memoria.globais, 4);
    }
    if !p.contexto.trim().is_empty() {
        s += &format!("\n## Contexto do projeto\n{}\n", p.contexto.trim());
    }
    let escopo_resolvido = resolver_escopo_pasta(p, &p.pasta);
    if let Some((ws, proj)) = escopo_resolvido {
        s += &format!(
            "\n## Memória do projeto e Regras no Grafo\n\
             - Todo acesso e trabalho feito nesta pasta de projeto é salvo automaticamente no ai-memory (workspace=\"{ws}\", project=\"{proj}\").\n\
             - Use as ferramentas memory_* da Estação-ai com workspace=\"{ws}\" e project=\"{proj}\" para consultar decisões, regras e histórico.\n\
             - **IMPORTANTE — Regras específicas deste projeto:** sempre que você identificar uma regra importante, convenção obrigatória, restrição técnica ou invariante específica deste projeto, registre-a como regra no Grafo de Conhecimento usando `memory_write_page` em `_rules/<slug>.md` (`kind: \"rule\"`, `tier: \"procedural\"`) E/OU inclua uma linha isolada na sua resposta no formato:\n\
               `REGRA_PROJETO: <Título curto> | <Descrição clara da regra>`\n\
               Cada linha `REGRA_PROJETO:` será gravada automaticamente pela Estação I.A como nó de Regra (`_rules/`) no Grafo deste projeto.\n"
        );
        if !memoria.projeto.is_empty() {
            s += "Contexto recuperado da memória:\n";
            s += &formatar_paginas_memoria(&memoria.projeto, 6);
        }
    }
    let tarefas: Vec<String> = e
        .tarefas
        .iter()
        .filter(|t| t.projeto == p.id)
        .map(|t| {
            format!(
                "- [{}] {} → {}",
                t.status,
                t.titulo,
                t.agente
                    .as_deref()
                    .map_or_else(|| "sem modelo".to_owned(), nome)
            )
        })
        .collect();
    if !tarefas.is_empty() {
        s += &format!("\n## Quadro de tarefas\n{}\n", tarefas.join("\n"));
    }
    if let Some(t) = tarefa {
        s += &format!(
            "\n## Sua tarefa agora\n{}\n{}\nExecute a tarefa e termine com um resumo curto do que foi feito.\n",
            t.titulo, t.descricao
        );
        return s;
    }
    s += if canal == "geral" {
        "\n## Chat geral do projeto (mais recentes por último)\n"
    } else {
        "\n## Chat individual com o operador (mais recentes por último)\n"
    };
    for m in &conversa[inicio..] {
        s += &format!(
            "{}: {}\n",
            nome(&m.autor),
            resumir_corpo(&m.texto, MAX_HISTORICO)
        );
    }
    fecho(&mut s);
    s
}

#[derive(Clone, Serialize)]
pub(crate) struct LivroEstante {
    pub id: String,
    /// `tarefa`, `memoria` ou `debate`
    pub categoria: String,
    pub titulo: String,
    pub subtitulo: String,
    pub autor: String,
    pub projeto: String,
    pub cor: String,
    pub data: i64,
    pub conteudo: String,
    pub link: String,
}

#[derive(Serialize)]
struct EstanteResposta {
    livros: Vec<LivroEstante>,
}

/// `GET /estacao/api/estante`: livros da Estante de Conhecimento do Chalé 3D
/// (tarefas concluídas, páginas na memória e sínteses de debates).
pub(crate) async fn api_estante(
    State(state): State<Arc<WebState>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
) -> Response {
    let viewer_id = viewer.map(|axum::Extension(v)| v.user());
    let est = estacao(&state);
    let mut livros: Vec<LivroEstante> = Vec::new();

    {
        let e = est.estado.lock().await;
        let nome_ag = |id: &str| -> String {
            e.agente(id)
                .map(|a| a.nome.clone())
                .unwrap_or_else(|| "Equipe".into())
        };
        let nome_proj = |id: &str| -> String {
            e.projeto(id)
                .map(|p| p.nome.clone())
                .unwrap_or_else(|| "Projeto".into())
        };
        let cores_tarefa = ["#3d6b59", "#4f5d75", "#7c583c", "#5b4b7a", "#3a6678"];
        let mut concluidas: Vec<&Tarefa> = e
            .tarefas
            .iter()
            .filter(|t| t.status == "concluida")
            .collect();
        concluidas.sort_by_key(|t| std::cmp::Reverse(t.atualizado));
        for (i, t) in concluidas.into_iter().take(40).enumerate() {
            let mut corpo = String::new();
            if !t.descricao.trim().is_empty() {
                corpo.push_str(&format!("Objetivo:\n{}\n\n", t.descricao.trim()));
            }
            if !t.resultado.trim().is_empty() {
                corpo.push_str(&format!("Entrega concluída:\n{}\n", t.resultado.trim()));
            } else if !t.progresso.trim().is_empty() {
                corpo.push_str(&format!("Resumo:\n{}\n", t.progresso.trim()));
            } else {
                corpo.push_str("Tarefa concluída com sucesso pela equipe do projeto.");
            }
            let autor = t
                .agente
                .as_deref()
                .map(&nome_ag)
                .unwrap_or_else(|| "Equipe".into());
            let proj_nome = nome_proj(&t.projeto);
            livros.push(LivroEstante {
                id: format!("tf:{}", t.id),
                categoria: "tarefa".into(),
                titulo: t.titulo.clone(),
                subtitulo: format!("Concluída em {proj_nome}"),
                autor,
                projeto: proj_nome,
                cor: cores_tarefa[i % cores_tarefa.len()].into(),
                data: t.atualizado,
                conteudo: corpo.trim().to_owned(),
                link: format!("projetos/{}", crate::templates::encode_segment(&t.projeto)),
            });
        }

        // Livros de debates e avaliações do Mediador
        let mut por_sala: HashMap<String, Vec<&super::estado::AvaliacaoAgente>> = HashMap::new();
        for av in &e.avaliacoes {
            por_sala.entry(av.projeto.clone()).or_default().push(av);
        }
        let cores_debate = ["#7c4a3a", "#6e4c6b", "#8a5a36", "#5c4d3c"];
        let mut salas_debate: Vec<(String, Vec<&super::estado::AvaliacaoAgente>)> =
            por_sala.into_iter().collect();
        salas_debate.sort_by(|a, b| {
            let max_a = a.1.iter().map(|x| x.em).max().unwrap_or(0);
            let max_b = b.1.iter().map(|x| x.em).max().unwrap_or(0);
            max_b.cmp(&max_a)
        });
        for (i, (pid, mut avs)) in salas_debate.into_iter().take(20).enumerate() {
            avs.sort_by_key(|av| std::cmp::Reverse(av.em));
            let proj_nome = nome_proj(&pid);
            let data = avs.first().map(|a| a.em).unwrap_or(0);
            let mut corpo =
                format!("Síntese de avaliações registradas na sala \"{proj_nome}\":\n\n");
            for av in avs.iter().take(12) {
                corpo.push_str(&format!(
                    "• {} — Média {:.1}/10 (Clareza {}, Fundamentação {}, Colaboração {})\n",
                    av.agente_nome,
                    av.media,
                    av.nota_clareza,
                    av.nota_fundamentacao,
                    av.nota_colaboracao
                ));
                if !av.pontos_fortes.is_empty() {
                    corpo.push_str(&format!("  Pontos fortes: {}\n", av.pontos_fortes));
                }
                if !av.melhorar.is_empty() {
                    corpo.push_str(&format!("  Próximo ajuste: {}\n", av.melhorar));
                }
                corpo.push('\n');
            }
            livros.push(LivroEstante {
                id: format!("deb:{pid}"),
                categoria: "debate".into(),
                titulo: format!("Caderno de Debate: {proj_nome}"),
                subtitulo: format!("{} avaliação(ões) do Mediador", avs.len()),
                autor: "Mediador".into(),
                projeto: proj_nome,
                cor: cores_debate[i % cores_debate.len()].into(),
                data,
                conteudo: corpo.trim().to_owned(),
                link: "chat".into(),
            });
        }
    }

    // Livros da Memória / Wiki e projetos capturados na máquina (páginas, handoffs e sinais)
    let aprendizados =
        crate::routes::learnings::load_all_project_learnings(&state, viewer_id, 6, 6).await;
    let cores_mem = ["#335c7d", "#2d6a6a", "#4a5d8a", "#5c6b3d", "#6d5044"];
    let mut cor_idx = 0usize;
    for escopo_ap in aprendizados {
        let escopo_label = format!("{}/{}", escopo_ap.workspace, escopo_ap.project);
        for pg in &escopo_ap.pages {
            livros.push(LivroEstante {
                id: format!("mem:{escopo_label}/{}", pg.path),
                categoria: "memoria".into(),
                titulo: pg.title.clone(),
                subtitulo: format!("{} · {}", pg.kind, escopo_label),
                autor: if escopo_ap.agentes.is_empty() {
                    "Memória da Estação".into()
                } else {
                    escopo_ap.agentes.join(", ")
                },
                projeto: escopo_label.clone(),
                cor: cores_mem[cor_idx % cores_mem.len()].into(),
                data: pg.updated_at / 1_000_000,
                conteudo: pg.excerpt.clone(),
                link: crate::templates::page_href(
                    &escopo_ap.workspace,
                    &escopo_ap.project,
                    &pg.path,
                ),
            });
            cor_idx += 1;
        }
        if !escopo_ap.handoffs.is_empty() || !escopo_ap.signals.is_empty() {
            let mut corpo = format!("Resumo do que foi aprendido no projeto {escopo_label}:\n\n");
            if !escopo_ap.pasta.is_empty() {
                corpo.push_str(&format!("Pasta: {}\n", escopo_ap.pasta));
            }
            if !escopo_ap.agentes.is_empty() {
                corpo.push_str(&format!(
                    "Agentes ativos: {}\n",
                    escopo_ap.agentes.join(", ")
                ));
            }
            corpo.push_str(&format!(
                "Totais capturados: {} página(s), {} handoff(s), {} observação(ões)\n\n",
                escopo_ap.page_count, escopo_ap.handoff_count, escopo_ap.observation_count
            ));
            for h in &escopo_ap.handoffs {
                corpo.push_str(&format!("• [Handoff · {}] {}\n", h.from_agent, h.summary));
                if !h.files_touched.is_empty() {
                    corpo.push_str(&format!("  Arquivos: {}\n", h.files_touched.join(", ")));
                }
            }
            for sig in &escopo_ap.signals {
                let ag_suffix = if sig.agent.is_empty() {
                    String::new()
                } else {
                    format!(" · {}", sig.agent)
                };
                corpo.push_str(&format!("• [{}{}] {}\n", sig.kind, ag_suffix, sig.title));
                if !sig.detail.is_empty() {
                    corpo.push_str(&format!("  {}\n", sig.detail));
                }
            }
            livros.push(LivroEstante {
                id: format!("ext:{escopo_label}"),
                categoria: "memoria".into(),
                titulo: format!("Aprendizados: {}", escopo_ap.project),
                subtitulo: format!("Projeto na máquina · {escopo_label}"),
                autor: if escopo_ap.agentes.is_empty() {
                    "Agentes locais".into()
                } else {
                    escopo_ap.agentes.join(", ")
                },
                projeto: escopo_label,
                cor: cores_mem[cor_idx % cores_mem.len()].into(),
                data: escopo_ap.latest_activity_us / 1_000_000,
                conteudo: resumir_corpo(&corpo, 3200),
                link: crate::templates::project_href(&escopo_ap.workspace, &escopo_ap.project),
            });
            cor_idx += 1;
        }
    }

    livros.sort_by_key(|lv| std::cmp::Reverse(lv.data));
    (
        [("cache-control", "no-store")],
        Json(EstanteResposta { livros }),
    )
        .into_response()
}

// ------------------------------------------------ gestão (inspecionar, exportar, importar, excluir)

#[derive(Deserialize)]
pub(crate) struct InspecionarQuery {
    escopo: String,
}

#[derive(Serialize)]
struct PaginaInspecionada {
    path: String,
    title: String,
    tier: String,
    kind: String,
    pinned: bool,
    resumo: String,
    body: String,
    updated_at: i64,
}

#[derive(Serialize)]
struct SessaoInspecionada {
    id: String,
    agent_kind: String,
    started_at: i64,
    ended: bool,
    cwd: String,
}

#[derive(Serialize)]
struct ProjetoVinculadoResumo {
    id: String,
    nome: String,
}

#[derive(Serialize)]
struct InspecionarMemoriaResposta {
    escopo: String,
    pasta: String,
    tem_toml: bool,
    oculta: bool,
    projetos_vinculados: Vec<ProjetoVinculadoResumo>,
    total_paginas: u64,
    total_sessoes: u64,
    abertas: u64,
    total_entidades: usize,
    total_relacoes: usize,
    revisoes_pendentes: usize,
    paginas: Vec<PaginaInspecionada>,
    sessoes: Vec<SessaoInspecionada>,
    revisoes_aprendizado: Vec<RevisaoAprendizadoExportada>,
}

#[derive(Deserialize)]
pub(crate) struct ExportarMemoriasReq {
    #[serde(default)]
    escopos: Vec<String>,
    #[serde(default)]
    tudo: bool,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct RelacaoGrafoExportada {
    pub from_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_workspace: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_project: Option<String>,
    pub to_path: String,
    #[serde(default)]
    pub link_type: String,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct GrafoExportado {
    #[serde(default)]
    pub entidades: Vec<String>,
    #[serde(default)]
    pub relacoes: Vec<RelacaoGrafoExportada>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct RevisaoAprendizadoExportada {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub operation: String,
    pub target_path: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub confidence: f64,
    #[serde(default)]
    pub rationale: String,
    #[serde(default)]
    pub body_markdown: String,
    #[serde(default)]
    pub status: String,
    #[serde(default)]
    pub staged_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decided_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision_reason: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub provider: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct AprendizadoEstacaoExportado {
    #[serde(default)]
    pub contexto_global: String,
    #[serde(default)]
    pub avaliacoes: Vec<super::estado::AvaliacaoAgente>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
pub(super) struct ResumoPacoteMemoria {
    #[serde(default)]
    pub total_projetos: usize,
    #[serde(default)]
    pub total_paginas: usize,
    #[serde(default)]
    pub total_entidades: usize,
    #[serde(default)]
    pub total_relacoes: usize,
    #[serde(default)]
    pub total_revisoes_aprendizado: usize,
    #[serde(default)]
    pub revisoes_pendentes: usize,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PacoteMemoria {
    pub versao: u32,
    pub formato: String,
    #[serde(default)]
    pub exportado_em: i64,
    #[serde(default)]
    pub versao_app: String,
    #[serde(default)]
    pub resumo: ResumoPacoteMemoria,
    pub projetos: Vec<MemoriaExportada>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aprendizado_estacao: Option<AprendizadoEstacaoExportado>,
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct MemoriaExportada {
    pub escopo: String,
    #[serde(default)]
    pub pasta: String,
    #[serde(default)]
    pub sessoes_registradas: u64,
    pub paginas: Vec<PaginaExportada>,
    #[serde(default)]
    pub grafo: GrafoExportado,
    #[serde(default)]
    pub revisoes_aprendizado: Vec<RevisaoAprendizadoExportada>,
}

fn tier_semantic() -> String {
    "semantic".into()
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct PaginaExportada {
    pub path: String,
    #[serde(default)]
    pub title: String,
    #[serde(default = "tier_semantic")]
    pub tier: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub frontmatter: serde_json::Value,
    #[serde(default)]
    pub body: String,
    #[serde(default)]
    pub updated_at: i64,
}

#[derive(Deserialize)]
pub(crate) struct ImportarMemoriasReq {
    pacote: PacoteMemoria,
    #[serde(default)]
    selecionar: Vec<String>,
    #[serde(default)]
    modo: Option<String>,
}

#[derive(Serialize)]
struct DetalheImportacao {
    escopo: String,
    paginas: usize,
    revisoes: usize,
    substituida: bool,
}

#[derive(Serialize)]
struct ImportarMemoriasResposta {
    projetos_importados: usize,
    paginas_importadas: usize,
    revisoes_importadas: usize,
    detalhes: Vec<DetalheImportacao>,
}

#[derive(Serialize)]
struct EscopoResumoItem {
    escopo: String,
    pasta: String,
    paginas: u64,
    sessoes: u64,
    abertas: u64,
    entidades: u64,
    relacoes: u64,
    revisoes_pendentes: u64,
    revisoes_total: u64,
    oculta: bool,
    global: bool,
}

#[derive(Serialize)]
struct ResumoMemoriasResposta {
    total_escopos: usize,
    total_paginas: u64,
    total_entidades: u64,
    total_relacoes: u64,
    total_revisoes_pendentes: u64,
    total_revisoes: u64,
    escopos: Vec<EscopoResumoItem>,
}

struct PaginaArmazenada {
    path: String,
    title: String,
    tier: String,
    kind: String,
    pinned: bool,
    frontmatter: serde_json::Value,
    body: String,
    updated_at: i64,
}

struct EscopoDetalhe {
    paginas: Vec<PaginaArmazenada>,
    sessoes: Vec<SessaoInspecionada>,
    grafo: GrafoExportado,
    revisoes_aprendizado: Vec<RevisaoAprendizadoExportada>,
    total_paginas: u64,
    total_sessoes: u64,
    abertas: u64,
    pasta: String,
}

fn kind_da_pagina(path: &str, frontmatter: &serde_json::Value) -> String {
    if let Some(k) = frontmatter.get("kind").and_then(|v| v.as_str()) {
        let limpo = k.trim();
        if !limpo.is_empty() {
            return limpo.to_owned();
        }
    }
    if path.starts_with("_rules/") {
        "rule".into()
    } else if path.starts_with("decisions/") {
        "decision".into()
    } else if path.starts_with("gotchas/") {
        "gotcha".into()
    } else if path.starts_with("concepts/") {
        "concept".into()
    } else if path.starts_with("procedures/") {
        "procedure".into()
    } else if path.starts_with("sessions/") {
        "session".into()
    } else if path.starts_with("_lint/") {
        "lint".into()
    } else {
        "note".into()
    }
}

fn classificar_erro_escopo(err: ScopeResolutionError, escopo: &str) -> (StatusCode, String) {
    match err {
        ScopeResolutionError::WorkspaceNotFound { .. }
        | ScopeResolutionError::ProjectNotFoundInWorkspace { .. } => (
            StatusCode::NOT_FOUND,
            format!("Memória não encontrada: {escopo}"),
        ),
        ScopeResolutionError::Forbidden(_) => (
            StatusCode::FORBIDDEN,
            "Sem permissão para acessar esta memória.".into(),
        ),
        other => (
            StatusCode::BAD_REQUEST,
            format!("Falha ao resolver memória {escopo}: {other}"),
        ),
    }
}

async fn resolver_escopo_leitura(
    state: &WebState,
    uid: Option<UserId>,
    ws: &str,
    proj: &str,
    escopo: &str,
) -> Result<ai_memory_store::ResolvedScope, (StatusCode, String)> {
    crate::routes::resolve_read_scope(state, uid, ws, proj)
        .await
        .map_err(|e| classificar_erro_escopo(e, escopo))
}

async fn ler_escopo_detalhado(
    state: &WebState,
    scope: ai_memory_store::ResolvedScope,
    limite_paginas: i64,
    limite_sessoes: usize,
) -> Result<EscopoDetalhe, String> {
    let (w, p) = (scope.workspace_id, scope.project_id);
    state
        .reader
        .with_conn(move |conn| {
            let total_paginas: u64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM pages WHERE workspace_id=?1 AND project_id=?2 AND is_latest=1",
                    rusqlite::params![w.as_bytes(), p.as_bytes()],
                    |r| Ok(r.get::<_, i64>(0)?.max(0) as u64),
                )
                .unwrap_or(0);
            let total_sessoes: u64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sessions WHERE workspace_id=?1 AND project_id=?2",
                    rusqlite::params![w.as_bytes(), p.as_bytes()],
                    |r| Ok(r.get::<_, i64>(0)?.max(0) as u64),
                )
                .unwrap_or(0);
            let abertas: u64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sessions WHERE workspace_id=?1 AND project_id=?2 AND ended_at IS NULL",
                    rusqlite::params![w.as_bytes(), p.as_bytes()],
                    |r| Ok(r.get::<_, i64>(0)?.max(0) as u64),
                )
                .unwrap_or(0);
            let pasta: String = conn
                .query_row(
                    "SELECT cwd FROM sessions WHERE workspace_id=?1 AND project_id=?2 AND cwd IS NOT NULL ORDER BY started_at DESC LIMIT 1",
                    rusqlite::params![w.as_bytes(), p.as_bytes()],
                    |r| r.get::<_, String>(0),
                )
                .unwrap_or_default();

            let mut stmt_p = conn.prepare(
                "SELECT path, COALESCE(title, path), tier, pinned, COALESCE(frontmatter_json, '{}'), COALESCE(body, ''), updated_at \
                 FROM pages \
                 WHERE workspace_id=?1 AND project_id=?2 AND is_latest=1 \
                 ORDER BY pinned DESC, updated_at DESC, path ASC \
                 LIMIT ?3",
            )?;
            let paginas = stmt_p
                .query_map(
                    rusqlite::params![w.as_bytes(), p.as_bytes(), limite_paginas],
                    |r| {
                        let path: String = r.get(0)?;
                        let fm_raw: String = r.get(4)?;
                        let frontmatter = serde_json::from_str::<serde_json::Value>(&fm_raw)
                            .unwrap_or(serde_json::Value::Null);
                        let kind = kind_da_pagina(&path, &frontmatter);
                        Ok(PaginaArmazenada {
                            path,
                            title: r.get(1)?,
                            tier: r.get(2)?,
                            kind,
                            pinned: r.get::<_, i64>(3)? != 0,
                            frontmatter,
                            body: r.get(5)?,
                            updated_at: r.get(6)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut stmt_s = conn.prepare(
                "SELECT LOWER(HEX(id)), agent_kind, started_at, ended_at IS NOT NULL, COALESCE(cwd, '') \
                 FROM sessions \
                 WHERE workspace_id=?1 AND project_id=?2 \
                 ORDER BY started_at DESC LIMIT ?3",
            )?;
            let sessoes = stmt_s
                .query_map(
                    rusqlite::params![w.as_bytes(), p.as_bytes(), limite_sessoes as i64],
                    |r| {
                        Ok(SessaoInspecionada {
                            id: r.get(0)?,
                            agent_kind: r.get(1)?,
                            started_at: r.get(2)?,
                            ended: r.get::<_, i64>(3)? != 0,
                            cwd: r.get(4)?,
                        })
                    },
                )?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut stmt_ent = conn.prepare(
                "SELECT name FROM entities WHERE workspace_id=?1 AND project_id=?2 ORDER BY name ASC",
            )?;
            let entidades = stmt_ent
                .query_map(rusqlite::params![w.as_bytes(), p.as_bytes()], |r| r.get::<_, String>(0))?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut stmt_rel = conn.prepare(
                "SELECT p_from.path, l.to_workspace, l.to_project, l.to_path, l.link_type \
                 FROM links l \
                 JOIN pages p_from ON p_from.id = l.from_page_id \
                 WHERE p_from.workspace_id=?1 AND p_from.project_id=?2 AND p_from.is_latest=1 \
                 ORDER BY p_from.path ASC, COALESCE(l.to_workspace, ''), COALESCE(l.to_project, ''), l.to_path ASC, l.link_type ASC",
            )?;
            let relacoes = stmt_rel
                .query_map(rusqlite::params![w.as_bytes(), p.as_bytes()], |r| {
                    Ok(RelacaoGrafoExportada {
                        from_path: r.get(0)?,
                        to_workspace: r.get(1)?,
                        to_project: r.get(2)?,
                        to_path: r.get(3)?,
                        link_type: r.get(4)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            let mut stmt_rev = conn.prepare(
                "SELECT LOWER(HEX(pr.id)), pr.operation, pr.target_path, pr.kind, pr.title, \
                 pr.confidence, pr.rationale, pr.body_markdown, pr.status, pr.staged_at, \
                 pr.decided_at, pr.decision_reason, r.provider, r.model \
                 FROM auto_improve_proposals pr \
                 LEFT JOIN auto_improve_runs r ON r.id = pr.run_id \
                 WHERE pr.workspace_id=?1 AND pr.project_id=?2 \
                 ORDER BY pr.staged_at ASC, pr.target_path ASC",
            )?;
            let revisoes_aprendizado = stmt_rev
                .query_map(rusqlite::params![w.as_bytes(), p.as_bytes()], |r| {
                    Ok(RevisaoAprendizadoExportada {
                        id: r.get(0)?,
                        operation: r.get(1)?,
                        target_path: r.get(2)?,
                        kind: r.get(3)?,
                        title: r.get(4)?,
                        confidence: r.get(5)?,
                        rationale: r.get(6)?,
                        body_markdown: r.get(7)?,
                        status: r.get(8)?,
                        staged_at: r.get(9)?,
                        decided_at: r.get(10)?,
                        decision_reason: r.get(11)?,
                        provider: r.get(12)?,
                        model: r.get(13)?,
                    })
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?;

            Ok(EscopoDetalhe {
                paginas,
                sessoes,
                grafo: GrafoExportado {
                    entidades,
                    relacoes,
                },
                revisoes_aprendizado,
                total_paginas,
                total_sessoes,
                abertas,
                pasta,
            })
        })
        .await
        .map_err(|e| format!("Falha ao consultar memória: {e}"))
}

/// Lista um resumo de todas as memórias deste computador (páginas, grafo de conhecimento e revisão de aprendizado).
pub(crate) async fn api_resumo_memorias(
    State(state): State<Arc<WebState>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
) -> Response {
    let uid = viewer.map(|v| v.0.user());
    let projetos = state
        .reader
        .list_projects_with_stats(uid)
        .await
        .unwrap_or_default();
    let ocultas: HashSet<String> = {
        let est_ref = estacao(&state);
        let e = est_ref.estado.lock().await;
        e.memorias_ocultas.iter().cloned().collect()
    };
    let contagens: HashMap<String, (String, u64, u64, u64, u64)> = state
        .reader
        .with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT w.name || '/' || pr.name, \
                 COALESCE((SELECT s.cwd FROM sessions s WHERE s.project_id = pr.id AND s.cwd IS NOT NULL ORDER BY s.started_at DESC LIMIT 1), ''), \
                 (SELECT COUNT(*) FROM entities e WHERE e.workspace_id = pr.workspace_id AND e.project_id = pr.id), \
                 (SELECT COUNT(*) FROM links l JOIN pages pg ON pg.id = l.from_page_id WHERE pg.workspace_id = pr.workspace_id AND pg.project_id = pr.id AND pg.is_latest = 1), \
                 (SELECT COUNT(*) FROM auto_improve_proposals ap WHERE ap.workspace_id = pr.workspace_id AND ap.project_id = pr.id AND ap.status = 'pending'), \
                 (SELECT COUNT(*) FROM auto_improve_proposals ap WHERE ap.workspace_id = pr.workspace_id AND ap.project_id = pr.id) \
                 FROM projects pr JOIN workspaces w ON w.id = pr.workspace_id",
            )?;
            let rows = stmt.query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    (
                        r.get::<_, String>(1)?,
                        r.get::<_, i64>(2)?.max(0) as u64,
                        r.get::<_, i64>(3)?.max(0) as u64,
                        r.get::<_, i64>(4)?.max(0) as u64,
                        r.get::<_, i64>(5)?.max(0) as u64,
                    ),
                ))
            })?;
            Ok(rows.filter_map(Result::ok).collect())
        })
        .await
        .unwrap_or_default();

    let mut escopos: Vec<EscopoResumoItem> = projetos
        .into_iter()
        .map(|p| {
            let escopo = format!("{}/{}", p.workspace_name, p.project_name);
            let (pasta, entidades, relacoes, revisoes_pendentes, revisoes_total) =
                contagens.get(&escopo).cloned().unwrap_or_default();
            EscopoResumoItem {
                global: escopo == ESCOPO_GLOBAL,
                oculta: ocultas.contains(&escopo),
                escopo,
                pasta,
                paginas: p.page_count,
                sessoes: p.session_count,
                abertas: p.open_session_count,
                entidades,
                relacoes,
                revisoes_pendentes,
                revisoes_total,
            }
        })
        .collect();
    escopos.sort_by(|a, b| match (a.global, b.global) {
        (true, false) => std::cmp::Ordering::Greater,
        (false, true) => std::cmp::Ordering::Less,
        _ => a.escopo.cmp(&b.escopo),
    });

    let total_paginas = escopos.iter().map(|e| e.paginas).sum();
    let total_entidades = escopos.iter().map(|e| e.entidades).sum();
    let total_relacoes = escopos.iter().map(|e| e.relacoes).sum();
    let total_revisoes_pendentes = escopos.iter().map(|e| e.revisoes_pendentes).sum();
    let total_revisoes = escopos.iter().map(|e| e.revisoes_total).sum();

    (
        [("cache-control", "no-store")],
        Json(ResumoMemoriasResposta {
            total_escopos: escopos.len(),
            total_paginas,
            total_entidades,
            total_relacoes,
            total_revisoes_pendentes,
            total_revisoes,
            escopos,
        }),
    )
        .into_response()
}

/// Inspeciona detalhadamente páginas e sessões de uma memória de projeto.
pub(crate) async fn api_inspecionar_memoria(
    State(state): State<Arc<WebState>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
    Query(query): Query<InspecionarQuery>,
) -> Response {
    let escopo = query.escopo.trim().to_owned();
    let (ws, proj) = match parse_escopo(&escopo) {
        Ok(par) => par,
        Err(msg) => return (StatusCode::BAD_REQUEST, msg).into_response(),
    };
    let uid = viewer.map(|v| v.0.user());
    let resolved = match resolver_escopo_leitura(&state, uid, ws, proj, &escopo).await {
        Ok(s) => s,
        Err((status, msg)) => return (status, msg).into_response(),
    };
    let detalhe = match ler_escopo_detalhado(&state, resolved, 500, 20).await {
        Ok(d) => d,
        Err(msg) => return (StatusCode::INTERNAL_SERVER_ERROR, msg).into_response(),
    };
    let (projetos_vinculados, oculta, tem_toml_vinculado) = {
        let est_ref = estacao(&state);
        let e = est_ref.estado.lock().await;
        let vinculados: Vec<ProjetoVinculadoResumo> = e
            .projetos
            .iter()
            .filter(|p| p.memoria == escopo)
            .map(|p| ProjetoVinculadoResumo {
                id: p.id.clone(),
                nome: p.nome.clone(),
            })
            .collect();
        let tem_toml = e
            .projetos
            .iter()
            .filter(|p| p.memoria == escopo && !p.pasta.trim().is_empty())
            .any(|p| {
                expandir_home(p.pasta.trim())
                    .join(".estacao-ai.toml")
                    .is_file()
            });
        (vinculados, e.memorias_ocultas.contains(&escopo), tem_toml)
    };
    let tem_toml = tem_toml_vinculado
        || (!detalhe.pasta.trim().is_empty()
            && expandir_home(detalhe.pasta.trim())
                .join(".estacao-ai.toml")
                .is_file());
    let paginas = detalhe
        .paginas
        .into_iter()
        .map(|pg| PaginaInspecionada {
            resumo: resumir_corpo(&pg.body, 220),
            path: pg.path,
            title: pg.title,
            tier: pg.tier,
            kind: pg.kind,
            pinned: pg.pinned,
            body: pg.body,
            updated_at: pg.updated_at,
        })
        .collect();
    let total_entidades = detalhe.grafo.entidades.len();
    let total_relacoes = detalhe.grafo.relacoes.len();
    let revisoes_pendentes = detalhe
        .revisoes_aprendizado
        .iter()
        .filter(|r| r.status == "pending")
        .count();
    (
        [("cache-control", "no-store")],
        Json(InspecionarMemoriaResposta {
            escopo,
            pasta: detalhe.pasta,
            tem_toml,
            oculta,
            projetos_vinculados,
            total_paginas: detalhe.total_paginas,
            total_sessoes: detalhe.total_sessoes,
            abertas: detalhe.abertas,
            total_entidades,
            total_relacoes,
            revisoes_pendentes,
            paginas,
            sessoes: detalhe.sessoes,
            revisoes_aprendizado: detalhe.revisoes_aprendizado,
        }),
    )
        .into_response()
}

/// Exporta uma, várias ou todas as memórias do computador em formato portátil `estacao-ai-memoria-v1`
/// (incluindo grafo de conhecimento e fila/histórico de revisão de aprendizado).
pub(crate) async fn api_exportar_memorias(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
    headers: HeaderMap,
    Json(req): Json<ExportarMemoriasReq>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let uid = viewer.map(|v| v.0.user());
    let mut vistoria = HashSet::new();
    let mut alvos = Vec::new();
    if req.tudo {
        let todos = state
            .reader
            .list_projects_with_stats(uid)
            .await
            .unwrap_or_default();
        for p in todos {
            let escopo = format!("{}/{}", p.workspace_name, p.project_name);
            if vistoria.insert(escopo.clone()) {
                alvos.push(escopo);
            }
        }
        alvos.sort_by(|a, b| match (a == ESCOPO_GLOBAL, b == ESCOPO_GLOBAL) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.cmp(b),
        });
    } else {
        for raw in req.escopos {
            let limpo = raw.trim().to_owned();
            if !limpo.is_empty() && vistoria.insert(limpo.clone()) {
                alvos.push(limpo);
            }
        }
    }
    if alvos.is_empty() {
        return (
            StatusCode::BAD_REQUEST,
            if req.tudo {
                "Nenhuma memória registrada neste computador para exportar."
            } else {
                "Selecione ao menos uma memória para exportar."
            },
        )
            .into_response();
    }
    let mut projetos = Vec::with_capacity(alvos.len());
    let mut total_paginas = 0usize;
    let mut total_entidades = 0usize;
    let mut total_relacoes = 0usize;
    let mut total_revisoes_aprendizado = 0usize;
    let mut revisoes_pendentes = 0usize;
    for escopo in alvos {
        let (ws, proj) = match parse_escopo(&escopo) {
            Ok(par) => par,
            Err(msg) => return (StatusCode::BAD_REQUEST, msg).into_response(),
        };
        let resolved = match resolver_escopo_leitura(&state, uid, ws, proj, &escopo).await {
            Ok(s) => s,
            Err((status, msg)) => return (status, msg).into_response(),
        };
        // SQLite LIMIT -1 exports every page, including the frontmatter that
        // rebuilds entities and typed relations on the destination machine.
        let detalhe = match ler_escopo_detalhado(&state, resolved, -1, 1).await {
            Ok(d) => d,
            Err(msg) => return (StatusCode::INTERNAL_SERVER_ERROR, msg).into_response(),
        };
        let paginas: Vec<PaginaExportada> = detalhe
            .paginas
            .into_iter()
            .map(|pg| PaginaExportada {
                path: pg.path,
                title: pg.title,
                tier: pg.tier,
                pinned: pg.pinned,
                frontmatter: pg.frontmatter,
                body: pg.body,
                updated_at: pg.updated_at,
            })
            .collect();
        total_paginas += paginas.len();
        total_entidades += detalhe.grafo.entidades.len();
        total_relacoes += detalhe.grafo.relacoes.len();
        total_revisoes_aprendizado += detalhe.revisoes_aprendizado.len();
        revisoes_pendentes += detalhe
            .revisoes_aprendizado
            .iter()
            .filter(|r| r.status == "pending")
            .count();
        projetos.push(MemoriaExportada {
            escopo,
            pasta: detalhe.pasta,
            sessoes_registradas: detalhe.total_sessoes,
            paginas,
            grafo: detalhe.grafo,
            revisoes_aprendizado: detalhe.revisoes_aprendizado,
        });
    }
    let aprendizado_estacao = if req.tudo {
        let est_ref = estacao(&state);
        let e = est_ref.estado.lock().await;
        if e.contexto_global.trim().is_empty() && e.avaliacoes.is_empty() {
            None
        } else {
            Some(AprendizadoEstacaoExportado {
                contexto_global: e.contexto_global.clone(),
                avaliacoes: e.avaliacoes.clone(),
            })
        }
    } else {
        None
    };
    let resumo = ResumoPacoteMemoria {
        total_projetos: projetos.len(),
        total_paginas,
        total_entidades,
        total_relacoes,
        total_revisoes_aprendizado,
        revisoes_pendentes,
    };
    Json(PacoteMemoria {
        versao: 1,
        formato: FORMATO_PACOTE_MEMORIA.into(),
        exportado_em: agora(),
        versao_app: env!("CARGO_PKG_VERSION").into(),
        resumo,
        projetos,
        aprendizado_estacao,
    })
    .into_response()
}

// Operações explícitas de gestão de memória da Estação-ai, protegidas por
// sessão Nostr (`exigir_sessao`), CSRF/Origin (`X-Estacao-UI`) e `require_admin`.
#[allow(clippy::disallowed_methods)]
async fn purgar_escopo(
    state: &WebState,
    resolved: ai_memory_store::ResolvedScope,
    escopo: &str,
    uid: Option<UserId>,
    actor: &ActorContext,
) -> Result<ai_memory_store::PurgeSummary, String> {
    let (ws, proj) = parse_escopo(escopo)?;
    let purge_ctx = AdmissionContext {
        workspace: ws.to_owned(),
        project: proj.to_owned(),
        op: AdmissionOp::PurgeProject,
        actor: actor.clone(),
        ..Default::default()
    };
    state
        .wiki
        .admit_purge_project(resolved.workspace_id, resolved.project_id, Some(purge_ctx))
        .await
        .map_err(|e| format!("Exclusão bloqueada pela política da wiki: {e}"))?;
    let summary = state
        .wiki
        .writer()
        .purge_project(
            resolved.workspace_id,
            resolved.project_id,
            escopo,
            uid,
            false,
            Compaction::Skip,
            PurgeMode::Commit,
        )
        .await
        .map_err(|e| match e {
            StoreError::ManagedRunActive { .. } => {
                "Há uma execução ativa vinculada a esta memória; aguarde terminar antes de excluir."
                    .to_owned()
            }
            other => format!("Não consegui excluir a memória {escopo}: {other}"),
        })?;
    if let Err(e) = state
        .wiki
        .remove_project_dir(resolved.workspace_id, resolved.project_id)
        .await
    {
        tracing::warn!(erro = %e, escopo, "falha parcial ao limpar diretório wiki após exclusão no banco");
    }
    Ok(summary)
}

/// Exclui permanentemente a memória de um projeto e desvincula projetos locais que apontavam para ela.
pub(super) async fn excluir_memoria(
    state: &WebState,
    est: Arc<Estacao>,
    escopo: &str,
    uid: Option<UserId>,
    actor: ActorContext,
) -> Result<Option<String>, String> {
    let limpo = escopo.trim();
    if limpo == ESCOPO_GLOBAL {
        return Err("A memória global (default/_global) não pode ser excluída.".into());
    }
    let (ws, proj) = parse_escopo(limpo)?;
    let resolved = resolver_escopo_leitura(state, uid, ws, proj, limpo)
        .await
        .map_err(|(_, msg)| msg)?;
    let summary = purgar_escopo(state, resolved, limpo, uid, &actor).await?;
    est.mudar(|e| {
        e.memorias_ocultas.retain(|x| x != limpo);
        for p in &mut e.projetos {
            if p.memoria == limpo {
                p.memoria.clear();
            }
        }
        Ok(())
    })
    .await?;
    Ok(Some(format!(
        "Memória {limpo} excluída ({} página(s), {} sessão(ões)).",
        summary.pages_deleted, summary.sessions_deleted
    )))
}

struct PaginaValidada {
    path: PagePath,
    tier: Tier,
    pinned: bool,
    title: Option<String>,
    frontmatter: serde_json::Value,
    body: String,
}

struct RevisaoValidada {
    target_path: PagePath,
    kind: String,
    title: String,
    confidence: f64,
    rationale: String,
    body_markdown: String,
    provider: Option<String>,
    model: Option<String>,
}

struct ProjetoImportadoValidado {
    escopo: String,
    ws: String,
    proj: String,
    pasta: Option<String>,
    paginas: Vec<PaginaValidada>,
    revisoes_pendentes: Vec<RevisaoValidada>,
}

fn validar_frontmatter_seguro(
    escopo: &str,
    path: &str,
    fm: &serde_json::Value,
) -> Result<(), String> {
    let Some(obj) = fm.as_object() else {
        return Ok(());
    };
    for key in ["entities", "tags"] {
        if let Some(val) = obj.get(key)
            && !val.is_null()
            && !val
                .as_array()
                .is_some_and(|arr| arr.iter().all(|v| v.is_string()))
        {
            return Err(format!(
                "Frontmatter inválido em {escopo} ({path}): '{key}' deve ser lista de textos."
            ));
        }
    }
    if let Some(rel) = obj.get("relations")
        && !rel.is_null()
    {
        let valid = rel.as_object().is_some_and(|m| {
            m.values().all(|v| {
                v.as_array()
                    .is_some_and(|arr| arr.iter().all(|item| item.is_string()))
            })
        });
        if !valid {
            return Err(format!(
                "Frontmatter inválido em {escopo} ({path}): 'relations' inválido."
            ));
        }
    }
    Ok(())
}

fn validar_lote_importacao(
    req: ImportarMemoriasReq,
) -> Result<
    (
        Vec<ProjetoImportadoValidado>,
        Option<AprendizadoEstacaoExportado>,
        bool,
    ),
    String,
> {
    if req.pacote.formato != FORMATO_PACOTE_MEMORIA || req.pacote.versao != 1 {
        return Err(
            "Arquivo de backup inválido ou versão incompatível (esperado estacao-ai-memoria-v1)."
                .into(),
        );
    }
    let substituir = match req.modo.as_deref() {
        None | Some("") | Some("mesclar") => false,
        Some("substituir") => true,
        Some(_) => {
            return Err("Modo de importação inválido (use 'mesclar' ou 'substituir').".into());
        }
    };
    let filtro: Option<HashSet<String>> = (!req.selecionar.is_empty()).then(|| {
        req.selecionar
            .into_iter()
            .map(|s| s.trim().to_owned())
            .filter(|s| !s.is_empty())
            .collect()
    });
    let mut vistos = HashSet::new();
    let mut validados = Vec::new();
    let aprendizado_estacao = req.pacote.aprendizado_estacao;
    for item in req.pacote.projetos {
        let escopo = item.escopo.trim().to_owned();
        if let Some(ref f) = filtro
            && !f.contains(&escopo)
        {
            continue;
        }
        if !vistos.insert(escopo.clone()) {
            continue;
        }
        let (ws, proj) = {
            let (w, p) = parse_escopo(&escopo)?;
            (w.to_owned(), p.to_owned())
        };
        if substituir && escopo == ESCOPO_GLOBAL {
            return Err(
                "O modo Substituir não é permitido em default/_global; use Mesclar.".into(),
            );
        }
        const MAX_PAGINAS_IMPORTACAO: usize = 2_000;
        if item.paginas.len() > MAX_PAGINAS_IMPORTACAO {
            return Err(format!(
                "O projeto {escopo} excede o limite de {MAX_PAGINAS_IMPORTACAO} páginas por importação."
            ));
        }
        let mut paginas = Vec::with_capacity(item.paginas.len().min(MAX_PAGINAS_IMPORTACAO));
        for pg in item.paginas {
            let path = PagePath::new(pg.path.trim())
                .map_err(|e| format!("Caminho inválido em {escopo} ({}): {e}", pg.path))?;
            path.ensure_portable()
                .map_err(|e| format!("Caminho não portátil em {escopo} ({}): {e}", pg.path))?;
            let tier_raw = pg.tier.trim();
            let tier = if tier_raw.is_empty() {
                Tier::Semantic
            } else {
                tier_raw
                    .parse::<Tier>()
                    .map_err(|e| format!("Tier inválido em {escopo} ({}): {e}", pg.path))?
            };
            let mut fm = match pg.frontmatter {
                serde_json::Value::Object(mut map) => {
                    map.remove("last_modified_by");
                    serde_json::Value::Object(map)
                }
                _ => serde_json::Value::Null,
            };
            if let serde_json::Value::Object(ref mut map) = fm {
                map.remove("path");
            }
            if substituir {
                validar_frontmatter_seguro(&escopo, path.as_str(), &fm)?;
            }
            let title = (!pg.title.trim().is_empty()).then(|| pg.title.trim().to_owned());
            paginas.push(PaginaValidada {
                path,
                tier,
                pinned: pg.pinned,
                title,
                frontmatter: fm,
                body: pg.body,
            });
        }
        let mut revisoes_pendentes = Vec::new();
        for rev in item.revisoes_aprendizado {
            if !rev.status.trim().is_empty() && rev.status != "pending" {
                continue;
            }
            let target_path = PagePath::new(rev.target_path.trim()).map_err(|e| {
                format!(
                    "Caminho inválido na revisão de aprendizado em {escopo} ({}): {e}",
                    rev.target_path
                )
            })?;
            target_path.ensure_portable().map_err(|e| {
                format!(
                    "Caminho não portátil na revisão em {escopo} ({}): {e}",
                    rev.target_path
                )
            })?;
            let title = if rev.title.trim().is_empty() {
                target_path.as_str().to_owned()
            } else {
                rev.title.trim().to_owned()
            };
            let kind = if rev.kind.trim().is_empty() {
                "learning".to_owned()
            } else {
                rev.kind.trim().to_owned()
            };
            let confidence = if rev.confidence.is_finite() {
                rev.confidence.clamp(0.0, 1.0)
            } else {
                0.5
            };
            revisoes_pendentes.push(RevisaoValidada {
                target_path,
                kind,
                title,
                confidence,
                rationale: rev.rationale,
                body_markdown: rev.body_markdown,
                provider: rev.provider,
                model: rev.model,
            });
        }
        let pasta = (!item.pasta.trim().is_empty()).then(|| item.pasta.trim().to_owned());
        validados.push(ProjetoImportadoValidado {
            escopo,
            ws,
            proj,
            pasta,
            paginas,
            revisoes_pendentes,
        });
    }
    if validados.is_empty() {
        return Err("Nenhuma memória selecionada para importar.".into());
    }
    Ok((validados, aprendizado_estacao, substituir))
}

/// Importa memórias (páginas, grafo de conhecimento e revisão de aprendizado) para SQLite e Markdown.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn api_importar_memorias(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    level: Option<axum::Extension<ai_memory_core::AuthLevel>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
    actor_ext: Option<axum::Extension<ActorContext>>,
    headers: HeaderMap,
    Json(req): Json<ImportarMemoriasReq>,
) -> Response {
    if let Err(recusa) = autorizar(&i18n, &state, level, &headers).await {
        return recusa;
    }
    let (itens, aprendizado_estacao, substituir) = match validar_lote_importacao(req) {
        Ok(par) => par,
        Err(msg) => return (StatusCode::BAD_REQUEST, msg).into_response(),
    };
    let uid = viewer.map(|v| v.0.user());
    let actor = actor_ext
        .map(|axum::Extension(a)| a)
        .unwrap_or_else(ActorContext::anonymous);

    let mut detalhes = Vec::with_capacity(itens.len());
    let mut total_paginas = 0usize;
    let mut total_revisoes = 0usize;
    let mut importados = Vec::with_capacity(itens.len());

    for item in itens {
        let mut substituida = false;
        if substituir
            && let Ok(existing) =
                crate::routes::resolve_read_scope(&state, uid, &item.ws, &item.proj).await
        {
            if let Err(msg) = purgar_escopo(&state, existing, &item.escopo, uid, &actor).await {
                return (StatusCode::CONFLICT, msg).into_response();
            }
            substituida = true;
        }
        let ws_id = match state.wiki.writer().get_or_create_workspace(&item.ws).await {
            Ok(id) => id,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao preparar workspace {}: {e}", item.ws),
                )
                    .into_response();
            }
        };
        let (proj_id, _) = match state
            .wiki
            .writer()
            .get_or_create_project_as(ws_id, &item.proj, item.pasta, uid)
            .await
        {
            Ok(res) => res,
            Err(e) => {
                return (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    format!("Falha ao preparar projeto {}: {e}", item.escopo),
                )
                    .into_response();
            }
        };
        let gravadas = item.paginas.len();
        let requests = item
            .paginas
            .into_iter()
            .map(|pg| WritePageRequest {
                workspace_id: ws_id,
                project_id: proj_id,
                path: pg.path,
                frontmatter: pg.frontmatter,
                body: pg.body,
                tier: pg.tier,
                pinned: pg.pinned,
                title: pg.title,
                admission_ctx: None,
                author_id: uid,
                evidence: Vec::new(),
                actor: actor.clone(),
            })
            .collect();
        if let Err(e) = state.wiki.apply_batch(requests).await {
            return (
                StatusCode::INTERNAL_SERVER_ERROR,
                format!("Erro ao importar página de {}: {e}", item.escopo),
            )
                .into_response();
        }
        let mut revisoes_gravadas = 0usize;
        if !item.revisoes_pendentes.is_empty() {
            let existentes: HashSet<String> = state
                .reader
                .with_conn(move |conn| {
                    let mut stmt = conn.prepare(
                        "SELECT path FROM pages WHERE workspace_id=?1 AND project_id=?2 AND is_latest=1",
                    )?;
                    let rows = stmt.query_map(rusqlite::params![ws_id.as_bytes(), proj_id.as_bytes()], |r| {
                        r.get::<_, String>(0)
                    })?;
                    Ok(rows.filter_map(Result::ok).collect())
                })
                .await
                .unwrap_or_default();
            let mut by_provider: BTreeMap<
                (Option<String>, Option<String>),
                Vec<NewAutoImproveProposal>,
            > = BTreeMap::new();
            for rev in item.revisoes_pendentes {
                let operation = if existentes.contains(rev.target_path.as_str()) {
                    AutoImproveProposalOperation::Update
                } else {
                    AutoImproveProposalOperation::Create
                };
                by_provider
                    .entry((rev.provider, rev.model))
                    .or_default()
                    .push(NewAutoImproveProposal {
                        operation,
                        target_path: rev.target_path,
                        kind: rev.kind,
                        title: rev.title,
                        confidence: rev.confidence,
                        rationale: rev.rationale,
                        evidence_json: serde_json::json!([]),
                        body_markdown: rev.body_markdown,
                        artifact_sha256: None,
                        edit_mode: None,
                        patch_json: None,
                        expected_base_body_sha256: None,
                    });
            }
            for ((provider, model), proposals) in by_provider {
                match state
                    .wiki
                    .writer()
                    .stage_auto_improve_run_for_owner(
                        StageAutoImproveRun {
                            workspace_id: ws_id,
                            project_id: proj_id,
                            session_id: None,
                            provider,
                            model,
                            summary: Some("Importado de backup portátil da Estação I.A".into()),
                            warnings_json: serde_json::json!([]),
                            rejected_candidates_json: serde_json::json!([]),
                            config_json: serde_json::json!({"source": "estacao-import"}),
                            proposal_actor: actor.clone(),
                            proposals,
                        },
                        None,
                    )
                    .await
                {
                    Ok(report) => revisoes_gravadas += report.proposal_ids.len(),
                    Err(e) => {
                        return (
                            StatusCode::INTERNAL_SERVER_ERROR,
                            format!(
                                "Erro ao importar revisão de aprendizado de {}: {e}",
                                item.escopo
                            ),
                        )
                            .into_response();
                    }
                }
            }
        }
        total_paginas += gravadas;
        total_revisoes += revisoes_gravadas;
        importados.push(item.escopo.clone());
        detalhes.push(DetalheImportacao {
            escopo: item.escopo,
            paginas: gravadas,
            revisoes: revisoes_gravadas,
            substituida,
        });
    }

    let _ = estacao(&state)
        .mudar(|e| {
            e.memorias_ocultas.retain(|x| !importados.contains(x));
            if let Some(ref apr) = aprendizado_estacao {
                if e.contexto_global.trim().is_empty() && !apr.contexto_global.trim().is_empty() {
                    e.contexto_global = apr.contexto_global.clone();
                }
                for av in &apr.avaliacoes {
                    let ja_existe = e.avaliacoes.iter().any(|x| {
                        x.em == av.em
                            && x.agente_id == av.agente_id
                            && x.projeto == av.projeto
                            && x.mensagem_id == av.mensagem_id
                    });
                    if !ja_existe {
                        e.avaliacoes.push(av.clone());
                    }
                }
            }
            Ok(())
        })
        .await;

    Json(ImportarMemoriasResposta {
        projetos_importados: detalhes.len(),
        paginas_importadas: total_paginas,
        revisoes_importadas: total_revisoes,
        detalhes,
    })
    .into_response()
}
