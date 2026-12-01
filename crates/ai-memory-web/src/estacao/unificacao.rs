//! Descoberta semântica e unificação física de projetos e conversas fragmentadas.
//!
//! Exemplo: caso existam 3 ou 4 conversas/projetos tratando de "transporte aipf",
//! o núcleo `.lua` + LLM Geral agrupa esses contextos, define um nome canônico
//! ("Transporte AIPF"), unifica mensagens, agentes, tarefas e escopo wiki/SQLite
//! em um único projeto e registra os aprendizados resultantes no grafo.

use std::collections::{BTreeMap, HashSet};

use ai_memory_core::{ActorContext, PagePath, Tier};
use ai_memory_store::MergeProjectPage;
use ai_memory_wiki::{AdmissionContext, AdmissionOp, WritePageRequest};
use serde::{Deserialize, Serialize};

use super::estado::{Estado, Mensagem, Projeto, RelatorioKernel, agora, eh_conversa, estacao};
use super::llm_geral::{UsoNucleo, chamar_llm_geral, extrair_json_bruto};
use crate::state::WebState;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct PlanoUnificacao {
    pub origens: Vec<String>,
    pub nome_canonico: String,
    #[serde(default)]
    pub escopo_canonico: String,
    #[serde(default)]
    pub resumo: String,
    #[serde(default)]
    pub aprendizados: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ResultadoUnificacao {
    pub ok: bool,
    pub nome_canonico: String,
    pub projeto_id: String,
    pub escopo_canonico: String,
    pub fundidos: Vec<String>,
    pub mensagens_mescladas: usize,
    pub paginas_migradas: usize,
    pub relatorio_id: Option<String>,
    pub mensagem: String,
}

const STOPWORDS: &[&str] = &[
    "a",
    "as",
    "o",
    "os",
    "um",
    "uma",
    "de",
    "do",
    "da",
    "dos",
    "das",
    "em",
    "no",
    "na",
    "nos",
    "nas",
    "por",
    "para",
    "com",
    "sem",
    "sobre",
    "entre",
    "e",
    "ou",
    "que",
    "se",
    "ao",
    "aos",
    "chat",
    "conversa",
    "conversas",
    "projeto",
    "projetos",
    "parte",
    "novo",
    "nova",
    "teste",
    "ajustes",
    "ajuste",
    "corrigir",
    "correcao",
    "the",
    "and",
    "for",
    "with",
    "about",
    "project",
    "session",
    "app",
    "aplicacao",
    "sistema",
    "geral",
];

fn remover_acentos_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'á' | 'à' | 'ã' | 'â' | 'ä' => 'a',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ó' | 'ò' | 'õ' | 'ô' | 'ö' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ç' => 'c',
            'ñ' => 'n',
            other => other,
        })
        .collect()
}

pub(crate) fn slugificar(texto: &str) -> String {
    let normal = remover_acentos_ascii(&texto.trim().to_lowercase());
    let mut slug = String::with_capacity(normal.len());
    let mut ultimo_hifen = false;
    for ch in normal.chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch);
            ultimo_hifen = false;
        } else if !slug.is_empty() && !ultimo_hifen {
            slug.push('-');
            ultimo_hifen = true;
        }
    }
    let limpo = slug.trim_matches('-').to_owned();
    if limpo.is_empty() {
        "projeto-unificado".into()
    } else {
        limpo.chars().take(64).collect()
    }
}

pub(crate) fn tokens_assunto(texto: &str) -> Vec<String> {
    let normal = remover_acentos_ascii(&texto.to_lowercase());
    let mut vistos = HashSet::new();
    let mut out = Vec::new();
    for raw in normal.split(|c: char| !c.is_ascii_alphanumeric()) {
        if raw.len() < 3 || STOPWORDS.contains(&raw) {
            continue;
        }
        if vistos.insert(raw.to_owned()) {
            out.push(raw.to_owned());
        }
    }
    out
}

fn perfil_tokens_projeto(estado: &Estado, p: &Projeto) -> Vec<String> {
    let mut texto = format!("{} {} {}", p.nome, p.descricao, p.contexto);
    let mut cont = 0usize;
    for m in estado.mensagens.iter().rev() {
        if m.projeto == p.id && !m.texto.trim().is_empty() {
            texto.push(' ');
            let trecho: String = m.texto.chars().take(240).collect();
            texto.push_str(&trecho);
            cont += 1;
            if cont >= 8 {
                break;
            }
        }
    }
    tokens_assunto(&texto)
}

fn escolher_nome_canonico(membros: &[&Projeto], _tokens: &[String]) -> String {
    // Prefere o nome mais limpo e representativo de um projeto (ou do maior título sem prefixos de chat).
    let mut melhor: Option<String> = None;
    let mut melhor_nota = i32::MIN;
    for p in membros {
        let limpo = p
            .nome
            .trim()
            .trim_start_matches("Chat ")
            .trim_start_matches("Conversa ")
            .trim_start_matches("chat ")
            .trim_start_matches("conversa ")
            .trim()
            .to_owned();
        if limpo.is_empty() || limpo.eq_ignore_ascii_case("Conversas") {
            continue;
        }
        let mut nota = 0i32;
        if !eh_conversa(p) {
            nota += 30;
        }
        if !p.pasta.trim().is_empty() {
            nota += 20;
        }
        nota -= limpo.split_whitespace().count() as i32;
        if nota > melhor_nota {
            melhor_nota = nota;
            melhor = Some(limpo);
        }
    }
    melhor.unwrap_or_else(|| "Projeto Unificado".into())
}

fn parse_escopo_ws_proj(escopo: &str, nome_fallback: &str) -> (String, String) {
    let limpo = escopo.trim();
    if let Some((ws, proj)) = limpo.split_once('/') {
        let w = ws.trim();
        let p = proj.trim();
        if !w.is_empty() && !p.is_empty() && !p.contains('/') {
            return (w.to_owned(), slugificar(p));
        }
    }
    ("default".into(), slugificar(nome_fallback))
}

/// Detecta deterministicamente grupos de projetos/conversas sobre o mesmo tema ou pasta.
pub(crate) fn detectar_grupos_deterministicos(estado: &Estado) -> Vec<PlanoUnificacao> {
    let candidatos: Vec<&Projeto> = estado
        .projetos
        .iter()
        .filter(|p| {
            !(p.nome == "Conversas" && p.pasta.trim().is_empty() && p.memoria.trim().is_empty())
        })
        .collect();
    if candidatos.len() < 2 {
        return Vec::new();
    }

    let perfis: Vec<Vec<String>> = candidatos
        .iter()
        .map(|p| perfil_tokens_projeto(estado, p))
        .collect();

    let n = candidatos.len();
    let mut visitado = vec![false; n];
    let mut planos = Vec::new();

    for i in 0..n {
        if visitado[i] {
            continue;
        }
        let mut grupo_idx = vec![i];
        visitado[i] = true;

        // Expansão por componente conexo simples entre itens que compartilham pasta ou >= 2 tokens de assunto.
        let mut cursor = 0usize;
        while cursor < grupo_idx.len() {
            let u = grupo_idx[cursor];
            cursor += 1;
            for v in 0..n {
                if visitado[v] {
                    continue;
                }
                let mesma_pasta = !candidatos[u].pasta.trim().is_empty()
                    && candidatos[u].pasta.trim() == candidatos[v].pasta.trim();
                let nome_u = tokens_assunto(&candidatos[u].nome);
                let nome_v = tokens_assunto(&candidatos[v].nome);
                let comuns_nome = nome_u.iter().filter(|t| nome_v.contains(t)).count();
                let comuns_totais = perfis[u].iter().filter(|t| perfis[v].contains(t)).count();
                let mesmo_nucleo = !nome_u.is_empty()
                    && !nome_v.is_empty()
                    && (comuns_nome >= 2
                        || (comuns_nome == 1
                            && (nome_u.len() <= 2 || nome_v.len() <= 2)
                            && comuns_totais >= 2));

                if mesma_pasta || mesmo_nucleo {
                    visitado[v] = true;
                    grupo_idx.push(v);
                }
            }
        }

        if grupo_idx.len() < 2 {
            continue;
        }
        let membros: Vec<&Projeto> = grupo_idx.iter().map(|&idx| candidatos[idx]).collect();
        let mut contagem_tokens: BTreeMap<String, usize> = BTreeMap::new();
        for &idx in &grupo_idx {
            for t in &perfis[idx] {
                *contagem_tokens.entry(t.clone()).or_insert(0) += 1;
            }
        }
        let mut comuns: Vec<(String, usize)> = contagem_tokens.into_iter().collect();
        comuns.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        let top_tokens: Vec<String> = comuns.into_iter().take(4).map(|(t, _)| t).collect();
        let nome_canonico = escolher_nome_canonico(&membros, &top_tokens);
        let ws = membros
            .iter()
            .filter_map(|p| p.memoria.split_once('/').map(|(w, _)| w.trim().to_owned()))
            .find(|w| !w.is_empty())
            .unwrap_or_else(|| "default".into());
        let escopo_canonico = format!("{ws}/{}", slugificar(&nome_canonico));
        let nomes_origens: Vec<String> = membros.iter().map(|p| p.nome.clone()).collect();

        planos.push(PlanoUnificacao {
            origens: membros.iter().map(|p| p.id.clone()).collect(),
            nome_canonico: nome_canonico.clone(),
            escopo_canonico,
            resumo: format!(
                "Contexto unificado automaticamente a partir de {} entradas ({}).",
                membros.len(),
                nomes_origens.join(", ")
            ),
            aprendizados: vec![format!(
                "Domínio unificado '{}' consolidando tópicos: {}",
                nome_canonico,
                if top_tokens.is_empty() {
                    "contexto contínuo".into()
                } else {
                    top_tokens.join(", ")
                }
            )],
        });
    }

    planos
}

/// Planeja grupos de unificação usando a LLM Geral (com fallback determinístico local).
pub(crate) async fn planejar_unificacao_projetos(
    state: &WebState,
    gasto_ciclo: &mut u64,
) -> Vec<PlanoUnificacao> {
    let est = estacao(state);
    let snapshot = est.estado.lock().await.clone();
    let base_det = detectar_grupos_deterministicos(&snapshot);

    if snapshot.projetos.len() < 2 {
        return base_det;
    }

    // Monta resumo compacto dos projetos/chats para que a LLM Geral também identifique
    // equivalências semânticas não literais quando disponível.
    let itens: Vec<serde_json::Value> = snapshot
        .projetos
        .iter()
        .take(24)
        .map(|p| {
            let ultimas: Vec<String> = snapshot
                .mensagens
                .iter()
                .rev()
                .filter(|m| m.projeto == p.id && !m.texto.trim().is_empty())
                .take(3)
                .map(|m| m.texto.chars().take(160).collect())
                .collect();
            serde_json::json!({
                "id": p.id,
                "nome": p.nome,
                "eh_chat": eh_conversa(p),
                "pasta": p.pasta,
                "memoria": p.memoria,
                "resumo_mensagens": ultimas,
            })
        })
        .collect();

    let prompt = format!(
        "Analise os projetos e chats abaixo e agrupe APENAS os que tratam do mesmo projeto/assunto (por exemplo, várias conversas sobre transporte aipf).\n\
         Responda SOMENTE JSON válido: {{\"grupos\":[{{\"origens\":[\"id1\",\"id2\"],\"nome_canonico\":\"Nome Claro\",\"resumo\":\"Síntese do contexto único\",\"aprendizados\":[\"Aprendizado chave\"]}}]}}.\n\
         Se nada precisar ser unificado, responda {{\"grupos\":[]}}.\n\
         Contextos:\n{}",
        serde_json::to_string(&itens).unwrap_or_default()
    );

    let Ok(resp) =
        chamar_llm_geral(state, None, &prompt, "", UsoNucleo::Unificacao, gasto_ciclo).await
    else {
        return base_det;
    };

    let Some(json) = extrair_json_bruto(&resp.texto) else {
        return base_det;
    };
    let Some(grupos_val) = json.get("grupos").and_then(|v| v.as_array()) else {
        return base_det;
    };

    let validos: HashSet<&str> = snapshot.projetos.iter().map(|p| p.id.as_str()).collect();
    let mut usados: HashSet<String> = HashSet::new();
    let mut planos_llm: Vec<PlanoUnificacao> = Vec::new();

    for g in grupos_val {
        let Ok(mut plano) = serde_json::from_value::<PlanoUnificacao>(g.clone()) else {
            continue;
        };
        plano
            .origens
            .retain(|id| validos.contains(id.as_str()) && usados.insert(id.clone()));
        if plano.origens.len() < 2 || plano.nome_canonico.trim().is_empty() {
            continue;
        }
        let ws = plano
            .origens
            .iter()
            .filter_map(|id| snapshot.projeto(id))
            .filter_map(|p| p.memoria.split_once('/').map(|(w, _)| w.trim().to_owned()))
            .find(|w| !w.is_empty())
            .unwrap_or_else(|| "default".into());
        if plano.escopo_canonico.trim().is_empty() {
            plano.escopo_canonico = format!("{ws}/{}", slugificar(&plano.nome_canonico));
        }
        planos_llm.push(plano);
    }

    if planos_llm.is_empty() {
        base_det
    } else {
        // Complementa com grupos determinísticos ainda não cobertos pela LLM.
        for det in base_det {
            if det.origens.iter().all(|id| !usados.contains(id)) {
                planos_llm.push(det);
            }
        }
        planos_llm
    }
}

/// Grava ou atualiza uma página Markdown estruturada (aprendizados, decisões, relatórios) na Wiki.
#[allow(clippy::disallowed_methods)]
pub(crate) async fn registrar_pagina_wiki(
    state: &WebState,
    escopo: &str,
    caminho: &str,
    titulo: &str,
    categoria: &str,
    corpo_md: &str,
    links: &[String],
) -> Result<(), String> {
    let (ws, proj) = parse_escopo_ws_proj(escopo, "geral");
    let page_path = PagePath::new(caminho.to_owned()).map_err(|e| e.to_string())?;
    let ws_id = state
        .wiki
        .writer()
        .get_or_create_workspace(&ws)
        .await
        .map_err(|e| e.to_string())?;
    let (proj_id, _) = state
        .wiki
        .writer()
        .get_or_create_project_as(ws_id, &proj, None, None)
        .await
        .map_err(|e| e.to_string())?;

    let mut refs = String::new();
    for l in links {
        let limpo = l.trim();
        if !limpo.is_empty() {
            refs.push_str(&format!("- [[{limpo}]]\n"));
        }
    }
    let body = if refs.is_empty() {
        corpo_md.to_owned()
    } else {
        format!("{corpo_md}\n\n## Conexões no Grafo\n\n{refs}")
    };

    let req = WritePageRequest {
        workspace_id: ws_id,
        project_id: proj_id,
        path: page_path,
        frontmatter: serde_json::json!({
            "title": titulo,
            "kind": categoria,
            "generated_by": "estacao-kernel-lua",
        }),
        body,
        tier: Tier::Semantic,
        pinned: true,
        title: Some(titulo.to_owned()),
        admission_ctx: Some(AdmissionContext {
            op: AdmissionOp::WritePage,
            ..Default::default()
        }),
        author_id: None,
        evidence: Vec::new(),
        actor: ActorContext::anonymous(),
    };
    state
        .wiki
        .write_page(req)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

#[allow(clippy::disallowed_methods)]
async fn migrar_paginas_escopo(
    state: &WebState,
    ws_src: &str,
    proj_src: &str,
    ws_dst: &str,
    proj_dst: &str,
) -> usize {
    if ws_src == ws_dst && proj_src == proj_dst {
        return 0;
    }
    let Ok(summaries) = state.reader.list_pages(ws_src, proj_src).await else {
        return 0;
    };
    if summaries.is_empty() {
        return 0;
    }
    let Ok(ws_id) = state.wiki.writer().get_or_create_workspace(ws_dst).await else {
        return 0;
    };
    let Ok((target_id, _)) = state
        .wiki
        .writer()
        .get_or_create_project_as(ws_id, proj_dst, None, None)
        .await
    else {
        return 0;
    };

    // Mesmo workspace: usa `Wiki::merge_project` nativo preservando histórico/links/entidades.
    if ws_src == ws_dst
        && let Ok(src_scope) =
            crate::routes::resolve_read_scope(state, None, ws_src, proj_src).await
        && src_scope.project_id != target_id
    {
        let src_id = src_scope.project_id;
        let mut plan = Vec::with_capacity(summaries.len());
        let mut preparado = true;
        for summary in &summaries {
            let Ok(path) = PagePath::new(summary.path.clone()) else {
                preparado = false;
                break;
            };
            let Ok(Some(src_meta)) = state
                .reader
                .page_meta(ws_src, proj_src, path.as_str())
                .await
            else {
                preparado = false;
                break;
            };
            let dst_id_pg = state
                .reader
                .page_meta(ws_dst, proj_dst, path.as_str())
                .await
                .ok()
                .flatten()
                .map(|m| m.id);
            let label = format!("{ws_src}/{proj_src}");
            match state.wiki.prepare_project_merge_file(
                ws_id,
                src_id,
                target_id,
                MergeProjectPage {
                    path,
                    source_page_id: src_meta.id,
                    target_page_id: dst_id_pg,
                    merged_page: None,
                },
                &label,
            ) {
                Ok(f) => plan.push(f),
                Err(_) => {
                    preparado = false;
                    break;
                }
            }
        }
        if preparado
            && state
                .wiki
                .merge_project(
                    ws_id,
                    src_id,
                    target_id,
                    plan,
                    Some(AdmissionContext {
                        op: AdmissionOp::MoveProject,
                        ..Default::default()
                    }),
                )
                .await
                .is_ok()
        {
            return summaries.len();
        }
    }

    // Fallback seguro (cross-workspace ou sessão externa aberta): copia as páginas atuais para o escopo destino.
    let mut migradas = 0usize;
    let Ok(src_scope) = crate::routes::resolve_read_scope(state, None, ws_src, proj_src).await
    else {
        return 0;
    };
    let src_ws_id = src_scope.workspace_id;
    let src_proj_id = src_scope.project_id;
    for summary in &summaries {
        let Ok(path) = PagePath::new(summary.path.clone()) else {
            continue;
        };
        let Ok(pg) = state.wiki.read_page(src_ws_id, src_proj_id, &path) else {
            continue;
        };
        if state
            .wiki
            .write_page(WritePageRequest {
                workspace_id: ws_id,
                project_id: target_id,
                path,
                frontmatter: pg.frontmatter,
                body: pg.body,
                tier: Tier::Semantic,
                pinned: true,
                title: Some(summary.title.clone()),
                admission_ctx: None,
                author_id: None,
                evidence: Vec::new(),
                actor: ActorContext::anonymous(),
            })
            .await
            .is_ok()
        {
            migradas += 1;
        }
    }
    migradas
}

/// Unifica fisicamente múltiplos projetos/conversas na Estação I.A e na Wiki/SQLite.
pub(crate) async fn executar_unificacao_fisica(
    state: &WebState,
    plano: &PlanoUnificacao,
    llm_usada: &str,
) -> Result<ResultadoUnificacao, String> {
    if plano.origens.len() < 2 {
        return Err("São necessários pelo menos 2 contextos para unificar.".into());
    }
    let nome_canonico = plano.nome_canonico.trim();
    if nome_canonico.is_empty() {
        return Err("Nome canônico do projeto unificado não pode ser vazio.".into());
    }
    let est = estacao(state);
    let (ws_dst, proj_dst) = parse_escopo_ws_proj(&plano.escopo_canonico, nome_canonico);
    let escopo_canonico = format!("{ws_dst}/{proj_dst}");

    // Identifica escopos antigos antes de remover os registros duplicados.
    let (escopos_origem, pastas_origem, alvo_id, fundidos_nomes, msgs_total) = est
        .mudar(|e| {
            let mut origens_reais: Vec<Projeto> = Vec::new();
            for id in &plano.origens {
                if let Some(p) = e.projeto(id)
                    && !origens_reais.iter().any(|x| x.id == p.id)
                {
                    origens_reais.push(p.clone());
                }
            }
            if origens_reais.len() < 2 {
                return Err("Menos de 2 projetos/chats encontrados para unificar.".into());
            }

            // Escolhe o projeto sobrevivente (priorizando projeto com pasta ou não-chat).
            origens_reais.sort_by_key(|p| {
                (
                    p.pasta.trim().is_empty(),
                    eh_conversa(p),
                    p.memoria.trim().is_empty(),
                )
            });
            let sobrevivente_id = origens_reais[0].id.clone();
            let ids_origem: HashSet<String> = origens_reais.iter().map(|p| p.id.clone()).collect();

            let escopos: Vec<String> = origens_reais
                .iter()
                .map(|p| p.memoria.trim().to_owned())
                .filter(|s| !s.is_empty() && s != &escopo_canonico)
                .collect();
            let pasta = origens_reais
                .iter()
                .map(|p| p.pasta.trim().to_owned())
                .find(|s| !s.is_empty())
                .unwrap_or_default();

            let primeira_mensagem = e
                .mensagens
                .iter()
                .filter(|m| {
                    ids_origem.contains(&m.projeto)
                        && m.autor == "voce"
                        && !m.texto.trim().is_empty()
                })
                .min_by_key(|m| m.em)
                .map(|m| m.texto.clone())
                .unwrap_or_default();
            let mut membros_unicos: Vec<String> = Vec::new();
            let mut contexto_partes: Vec<String> = Vec::new();
            let mut historico_unificados: Vec<String> = Vec::new();
            let mut compartilhado = false;
            let mut dono_npub = String::new();

            if !plano.resumo.trim().is_empty() {
                contexto_partes.push(plano.resumo.trim().to_owned());
            }
            for p in &origens_reais {
                compartilhado |= p.compartilhado;
                if dono_npub.is_empty() && !p.dono_npub.trim().is_empty() {
                    dono_npub = p.dono_npub.clone();
                }
                if p.nome != nome_canonico && !historico_unificados.contains(&p.nome) {
                    historico_unificados.push(p.nome.clone());
                }
                for ant in &p.unificado_de {
                    if !historico_unificados.contains(ant) {
                        historico_unificados.push(ant.clone());
                    }
                }
                for m in &p.membros_npub {
                    if !membros_unicos.contains(m) {
                        membros_unicos.push(m.clone());
                    }
                }
                let ctx = p.contexto.trim();
                if !ctx.is_empty() && !contexto_partes.contains(&ctx.to_owned()) {
                    contexto_partes.push(ctx.to_owned());
                }
            }

            // Atualiza projeto sobrevivente para ser o projeto unificado canônico.
            if let Some(alvo) = e.projetos.iter_mut().find(|p| p.id == sobrevivente_id) {
                alvo.nome = nome_canonico.to_owned();
                alvo.eh_chat = false;
                alvo.memoria = escopo_canonico.clone();
                if alvo.pasta.trim().is_empty() && !pasta.is_empty() {
                    alvo.pasta = pasta.clone();
                }
                if alvo.descricao.trim().is_empty() {
                    alvo.descricao = plano.resumo.clone();
                }
                alvo.agentes.clear();
                if alvo.objetivo_inicial.is_empty() {
                    alvo.objetivo_inicial = primeira_mensagem;
                }
                alvo.membros_npub = membros_unicos;
                alvo.compartilhado = compartilhado;
                alvo.dono_npub = dono_npub;
                alvo.contexto = contexto_partes.join("\n\n");
                for h in &historico_unificados {
                    if !alvo.unificado_de.contains(h) {
                        alvo.unificado_de.push(h.clone());
                    }
                }
            }

            // Remove os demais projetos absorvidos.
            e.projetos
                .retain(|p| p.id == sobrevivente_id || !ids_origem.contains(&p.id));

            // Reaponta tarefas, avaliações e mensagens deduplicadas para o projeto canônico.
            for t in &mut e.tarefas {
                if ids_origem.contains(&t.projeto) {
                    t.projeto = sobrevivente_id.clone();
                    t.agente = None;
                }
            }
            for av in &mut e.avaliacoes {
                if ids_origem.contains(&av.projeto) {
                    av.projeto = sobrevivente_id.clone();
                }
            }

            let mut vistas: HashSet<(String, i64, String)> = HashSet::new();
            let mut movidas: Vec<Mensagem> = Vec::new();
            let mut restantes: Vec<Mensagem> = Vec::new();
            for mut m in std::mem::take(&mut e.mensagens) {
                if ids_origem.contains(&m.projeto) {
                    m.projeto = sobrevivente_id.clone();
                    let chave = (m.autor.clone(), m.em, m.texto.trim().to_owned());
                    if vistas.insert(chave) {
                        movidas.push(m);
                    }
                } else {
                    restantes.push(m);
                }
            }
            movidas.sort_by_key(|m| m.em);
            let msgs_total = movidas.len();
            restantes.extend(movidas);
            e.mensagens = restantes;
            e.podar_mensagens(&sobrevivente_id);
            e.limpar_referencias_orfas();

            Ok((
                escopos,
                pasta,
                sobrevivente_id,
                historico_unificados,
                msgs_total,
            ))
        })
        .await?;

    // Garante vínculo com o escopo canônico e migra páginas dos escopos absorvidos.
    let mut paginas_migradas = 0usize;
    for escopo_antigo in &escopos_origem {
        if let Some((ws_s, proj_s)) = escopo_antigo.split_once('/') {
            paginas_migradas +=
                migrar_paginas_escopo(state, ws_s, proj_s, &ws_dst, &proj_dst).await;
        }
    }

    let aprs = if plano.aprendizados.is_empty() {
        vec![format!(
            "Unificação semântica de {} em '{}'",
            fundidos_nomes.join(", "),
            nome_canonico
        )]
    } else {
        plano.aprendizados.clone()
    };

    let corpo_aprendizado = format!(
        "# Contexto Unificado: {nome_canonico}\n\n{}\n\n## Origens consolidadas\n{}\n\n## O que está sendo aprendido\n{}",
        plano.resumo,
        fundidos_nomes
            .iter()
            .map(|n| format!("- {n}"))
            .collect::<Vec<_>>()
            .join("\n"),
        aprs.iter()
            .map(|a| format!("- {a}"))
            .collect::<Vec<_>>()
            .join("\n"),
    );
    let _ = registrar_pagina_wiki(
        state,
        &escopo_canonico,
        &format!("concepts/{proj_dst}-unificado.md"),
        &format!("Unificação: {nome_canonico}"),
        "concept",
        &corpo_aprendizado,
        &[nome_canonico.to_owned()],
    )
    .await;

    let mut relatorio_id = None;
    let msg_chat = format!(
        "Núcleo autônomo unificou {} contextos ({}) no projeto '{}'. Memória canônica: '{}'.",
        fundidos_nomes.len().max(2),
        fundidos_nomes.join(", "),
        nome_canonico,
        escopo_canonico
    );
    let _ = est
        .mudar(|e| {
            let rid = e.novo_id("rel");
            let rel = RelatorioKernel {
                id: rid.clone(),
                tipo: "unificacao".into(),
                projeto_id: alvo_id.clone(),
                projeto_nome: nome_canonico.to_owned(),
                escopo: escopo_canonico.clone(),
                titulo: format!("Unificação de projeto: {nome_canonico}"),
                resumo: msg_chat.clone(),
                detalhes_md: corpo_aprendizado.clone(),
                arquivos_alterados: if pastas_origem.is_empty() {
                    Vec::new()
                } else {
                    vec![pastas_origem.clone()]
                },
                aprendizados: aprs.clone(),
                llm_utilizada: llm_usada.to_owned(),
                tokens_gastos: 0,
                em: agora(),
            };
            e.kernel_relatorios.insert(0, rel);
            e.kernel_relatorios.truncate(80);
            let mid = e.novo_id("m");
            e.mensagens.push(Mensagem {
                id: mid,
                projeto: alvo_id.clone(),
                canal: "geral".into(),
                autor: "sistema".into(),
                texto: msg_chat.clone(),
                em: agora(),
                estado: "ok".into(),
            });
            relatorio_id = Some(rid);
            Ok(())
        })
        .await;

    Ok(ResultadoUnificacao {
        ok: true,
        nome_canonico: nome_canonico.to_owned(),
        projeto_id: alvo_id,
        escopo_canonico,
        fundidos: fundidos_nomes,
        mensagens_mescladas: msgs_total,
        paginas_migradas,
        relatorio_id,
        mensagem: msg_chat,
    })
}
