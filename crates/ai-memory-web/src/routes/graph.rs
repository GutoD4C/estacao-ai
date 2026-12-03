//! Read-only wiki link graph pages.
//!
//! `GET /graph` draws resolved wikilinks whose endpoints sit in different
//! projects. `GET /w/:workspace/:project/graph` draws the latest unexpired
//! pages in that project and the resolved same-project links among them.
//! Both answers are HTML: a circular SVG plus a table, with no JavaScript.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use askama::Template;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::response::{Html, IntoResponse, Response};

use ai_memory_store::{CrossProjectEdge, LinkGraph, PROJECT_LINK_GRAPH_MAX_NODES};

use crate::estacao::estado::{eh_conversa, estacao};
use crate::routes::learnings::{
    classify_learning_kind, load_all_project_learnings, load_scope_context,
};
use crate::state::WebState;
use crate::templates::{
    GraphEdgeRow, GraphProjectLink, GraphSvgEdge, GraphSvgNode, GraphView, encode_segment,
    graph_href, page_href, project_href,
};

/// Pixel centre of the SVG viewBox.
const SVG_CX: f64 = 400.0;
/// Pixel centre of the SVG viewBox.
const SVG_CY: f64 = 400.0;
/// Radius of the node circle.
const SVG_RADIUS: f64 = 300.0;
/// Characters kept in an SVG node label before an ellipsis.
const SVG_LABEL_CHARS: usize = 24;

/// Handler for `GET /graph`.
pub(crate) async fn global_handler(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
) -> Response {
    let viewer_id = viewer.map(|axum::Extension(viewer)| viewer.user());
    match render_global(&i18n, &state, viewer_id).await {
        Ok(html) => html.into_response(),
        Err(status) => status.into_response(),
    }
}

/// Handler for `GET /w/:workspace/:project/graph`.
pub(crate) async fn project_handler(
    axum::Extension(i18n): axum::Extension<ai_memory_core::i18n::Localizer>,
    State(state): State<Arc<WebState>>,
    viewer: Option<axum::Extension<ai_memory_core::AuthorizedViewer>>,
    Path((workspace, project)): Path<(String, String)>,
) -> Response {
    let viewer_id = viewer.as_ref().map(|axum::Extension(viewer)| viewer.user());
    let scope = match super::resolve_read_scope(&state, viewer_id, &workspace, &project).await {
        Ok(scope) => scope,
        Err(refusal) => return super::page::localized_refusal_response(&i18n, &refusal),
    };
    let graph = match state
        .reader
        .project_link_graph(scope.workspace_id, scope.project_id)
        .await
    {
        Ok(graph) => graph,
        Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    };
    let extras = load_scope_context(&state, scope.workspace_id, scope.project_id, 18).await;
    match render_project(&i18n, &workspace, &project, graph, &extras) {
        Ok(html) => html.into_response(),
        Err(status) => status.into_response(),
    }
}

async fn render_global(
    i18n: &ai_memory_core::i18n::Localizer,
    state: &WebState,
    viewer: Option<ai_memory_core::UserId>,
) -> Result<Html<String>, StatusCode> {
    let edges = state
        .reader
        .cross_project_edges(None, viewer)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    let (mut svg_nodes, mut svg_edges, mut rows) = aggregate_projects(&edges);

    let all_learnings = if viewer.is_none() {
        load_all_project_learnings(state, None, 6, 4).await
    } else {
        Vec::new()
    };
    let project_graphs: Vec<GraphProjectLink> = all_learnings
        .iter()
        .take(36)
        .map(|s| {
            let badge = match (s.page_count, s.observation_count) {
                (p, o) if p > 0 && o > 0 => format!("{p} pág. · {o} obs."),
                (p, _) if p > 0 => format!("{p} pág."),
                (_, o) => format!("{o} obs."),
            };
            GraphProjectLink {
                label: format!("{}/{}", s.workspace, s.project),
                href: graph_href(&s.workspace, &s.project),
                badge,
            }
        })
        .collect();

    let (e_nodes, e_edges, e_rows) = if viewer.is_none() {
        build_estacao_graph(state, None, &all_learnings).await
    } else {
        (Vec::new(), Vec::new(), Vec::new())
    };
    let has_estacao_nodes = !e_nodes.is_empty();
    let blurb = if has_estacao_nodes {
        let cross_links_only = !rows.is_empty();
        svg_nodes = e_nodes;
        svg_edges = e_edges;
        if !cross_links_only {
            rows = e_rows;
        } else {
            rows.extend(e_rows);
        }
        "Mapa neural interativo com projetos da Estação I.A e todos os projetos ativos na máquina (páginas, regras, handoffs, agentes e capturas).".into()
    } else {
        "Resolved wikilinks whose endpoints sit in different projects. \
         An edge is shown only when both ends are readable."
            .to_owned()
    };

    GraphView {
        i18n: i18n.clone(),
        is_project: false,
        workspace: String::new(),
        project: String::new(),
        project_href: String::new(),
        heading: "Link graph".into(),
        blurb,
        empty_message: "No cross-project links yet.".into(),
        truncated: false,
        shown: svg_nodes.len(),
        node_cap: 0,
        svg_nodes,
        svg_edges,
        rows,
        project_graphs,
        has_estacao_nodes,
    }
    .render()
    .map(Html)
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn is_scratch_project_name(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    lower == "scratch"
        || lower.starts_with("scratch-")
        || lower.starts_with("scratch_")
        || lower == "tmp"
        || lower.starts_with("tmp-")
        || lower.starts_with("tmp_")
        || lower == "temp"
        || lower.starts_with("temp-")
        || lower == "teste"
        || lower.starts_with("teste-")
        || lower == "test"
        || lower == "images"
        || lower.len() <= 2
}

fn scope_durable_page_count(scope: &crate::routes::learnings::ScopeLearnings) -> usize {
    scope
        .pages
        .iter()
        .filter(|pg| !pg.path.starts_with("sessions/") && !pg.path.starts_with("_lint/"))
        .count()
}

fn should_skip_noise_scope(
    scope: &crate::routes::learnings::ScopeLearnings,
    linked_scopes: &BTreeSet<String>,
) -> bool {
    let key = format!("{}/{}", scope.workspace, scope.project);
    if linked_scopes.contains(&key) {
        return false;
    }
    let durable_pages = scope_durable_page_count(scope);
    if durable_pages > 0 {
        return false;
    }
    is_scratch_project_name(&scope.project)
        || (scope.page_count == 0
            && scope.handoff_count == 0
            && scope.signals.is_empty()
            && scope.observation_count == 0)
}

fn is_direct_llm(ag: &crate::estacao::estado::Agente) -> bool {
    crate::estacao::estado::eh_llm_direta(ag)
}

fn canonical_llm_provider(fornecedor: &str, label: &str) -> String {
    let f = fornecedor.trim().to_ascii_lowercase();
    if !f.is_empty() {
        return match f.as_str() {
            "antigravity" | "antigravity-cli" | "agy" => "antigravity".to_owned(),
            "gemini" | "gemini-cli" => "gemini".to_owned(),
            "claude" | "claude-code" => "claude".to_owned(),
            other => other.to_owned(),
        };
    }
    let l = label.trim().to_ascii_lowercase();
    match l.as_str() {
        "claude code" | "claude" => "claude".to_owned(),
        "codex" => "codex".to_owned(),
        "antigravity" | "antigravity cli" => "antigravity".to_owned(),
        "opencode" => "opencode".to_owned(),
        "gemini cli" | "gemini" => "gemini".to_owned(),
        "pi" => "pi".to_owned(),
        "ollama" | "ollama (local)" => "ollama".to_owned(),
        _ => l,
    }
}

async fn build_estacao_graph(
    state: &WebState,
    _viewer: Option<ai_memory_core::UserId>,
    learnings: &[crate::routes::learnings::ScopeLearnings],
) -> (Vec<GraphSvgNode>, Vec<GraphSvgEdge>, Vec<GraphEdgeRow>) {
    struct RawNode {
        label: String,
        tooltip: String,
        href: String,
        color: &'static str,
        kind: &'static str,
        group: String,
    }
    fn add_node(
        raw_nodes: &mut Vec<RawNode>,
        index: &mut BTreeMap<String, usize>,
        key: String,
        node: RawNode,
    ) -> usize {
        if let Some(&idx) = index.get(&key) {
            return idx;
        }
        let idx = raw_nodes.len();
        index.insert(key, idx);
        raw_nodes.push(node);
        idx
    }

    let mut raw_nodes: Vec<RawNode> = Vec::new();
    let mut index: BTreeMap<String, usize> = BTreeMap::new();
    let mut raw_edges: Vec<(usize, usize)> = Vec::new();
    let mut linked_scopes: BTreeSet<String> = BTreeSet::new();
    let mut ag_id_to_idx: BTreeMap<String, usize> = BTreeMap::new();
    let mut llm_by_provider: BTreeMap<String, usize> = BTreeMap::new();
    let mut pending_agent_llm_links: Vec<(usize, String)> = Vec::new();

    {
        let est = estacao(state);
        let e = est.estado.lock().await;
        let mut projeto_group_by_id: BTreeMap<String, String> = BTreeMap::new();
        for p in e.projetos.iter().take(14) {
            let mem_trim = p.memoria.trim();
            let grp = if !mem_trim.is_empty() && mem_trim.contains('/') {
                linked_scopes.insert(mem_trim.to_owned());
                mem_trim.to_owned()
            } else {
                p.nome.clone()
            };
            projeto_group_by_id.insert(p.id.clone(), grp);
        }
        // 1. LLMs / CLIs diretas (sem papel especializado)
        for ag in e.agentes.iter().filter(|ag| is_direct_llm(ag)).take(12) {
            let prov_key = canonical_llm_provider(&ag.fornecedor, &ag.nome);
            let model_info = if ag.modelo.trim().is_empty() {
                ag.fornecedor.as_str()
            } else {
                ag.modelo.as_str()
            };
            let idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("llm:{prov_key}"),
                RawNode {
                    label: ag.nome.clone(),
                    tooltip: format!("LLM / CLI: {} ({model_info})", ag.nome),
                    href: "modelos".into(),
                    color: "#eab308",
                    kind: "LLM",
                    group: String::new(),
                },
            );
            ag_id_to_idx.insert(ag.id.clone(), idx);
            llm_by_provider.entry(prov_key).or_insert(idx);
        }
        // 2. Agentes com papel / especialidade definidos
        for ag in e.agentes.iter().filter(|ag| !is_direct_llm(ag)).take(18) {
            let eh_chat = crate::estacao::estado::grupo_do_agente(ag) == "chat";
            let role_desc = if !ag.papel.trim().is_empty() {
                ag.papel.trim()
            } else {
                ag.funcao.trim()
            };
            let model_info = if ag.modelo.trim().is_empty() {
                ag.fornecedor.as_str()
            } else {
                ag.modelo.as_str()
            };
            let idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("ag:{}", ag.id),
                RawNode {
                    label: ag.nome.clone(),
                    tooltip: format!(
                        "{} ({role_desc}): {} ({model_info})",
                        if eh_chat { "Agente de Chat" } else { "Agente" },
                        ag.nome
                    ),
                    href: "modelos".into(),
                    color: if eh_chat { "#f59e0b" } else { "#10b981" },
                    kind: "Agente",
                    group: String::new(),
                },
            );
            ag_id_to_idx.insert(ag.id.clone(), idx);
            if !eh_chat && !ag.fornecedor.trim().is_empty() {
                pending_agent_llm_links
                    .push((idx, canonical_llm_provider(&ag.fornecedor, &ag.nome)));
            }
        }
        for p in e.projetos.iter().take(14) {
            let is_chat = eh_conversa(p);
            let group = projeto_group_by_id
                .get(&p.id)
                .cloned()
                .unwrap_or_else(|| p.nome.clone());
            let p_idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("pr:{}", p.id),
                RawNode {
                    label: p.nome.clone(),
                    tooltip: format!("{}: {}", if is_chat { "Chat" } else { "Projeto" }, p.nome),
                    href: if is_chat {
                        "chat".into()
                    } else {
                        format!("projetos/{}", encode_segment(&p.id))
                    },
                    color: if is_chat { "#d97706" } else { "#2563eb" },
                    kind: if is_chat { "Chat" } else { "Projeto" },
                    group: group.clone(),
                },
            );
            for ag_id in &p.agentes {
                if let Some(&ag_idx) = ag_id_to_idx.get(ag_id) {
                    raw_edges.push((p_idx, ag_idx));
                }
            }
            if !is_chat && p.modo_llm_direto && p.agentes.is_empty() {
                for &llm_idx in llm_by_provider.values() {
                    raw_edges.push((p_idx, llm_idx));
                }
            }
            if !p.memoria.trim().is_empty()
                && let Some((ws, proj)) = p.memoria.split_once('/')
            {
                let m_idx = add_node(
                    &mut raw_nodes,
                    &mut index,
                    format!("mem:{ws}/{proj}"),
                    RawNode {
                        label: format!("{ws}/{proj}"),
                        tooltip: format!("Memória ligada: {ws}/{proj}"),
                        href: graph_href(ws, proj),
                        color: "#0ea5e9",
                        kind: "Memória",
                        group,
                    },
                );
                raw_edges.push((p_idx, m_idx));
            }
        }
        for t in e
            .tarefas
            .iter()
            .filter(|t| t.status == "concluida")
            .take(12)
        {
            let group = projeto_group_by_id
                .get(&t.projeto)
                .cloned()
                .unwrap_or_default();
            let t_idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("tf:{}", t.id),
                RawNode {
                    label: t.titulo.clone(),
                    tooltip: format!("Tarefa concluída: {}", t.titulo),
                    href: format!("projetos/{}", encode_segment(&t.projeto)),
                    color: "#a855f7",
                    kind: "Concluída",
                    group,
                },
            );
            if let Some(&p_idx) = index.get(&format!("pr:{}", t.projeto)) {
                raw_edges.push((p_idx, t_idx));
            }
            if let Some(ag_id) = &t.agente
                && let Some(&ag_idx) = ag_id_to_idx.get(ag_id)
            {
                raw_edges.push((ag_idx, t_idx));
            }
        }
    }

    // Prioriza projetos com memória durável ou ligados à Estação; remove escopos temporários vazios.
    const MAX_GRAPH_NODES: usize = 150;
    let mut included_pages: BTreeMap<(String, String, String), usize> = BTreeMap::new();
    let mut curated_scopes: Vec<&crate::routes::learnings::ScopeLearnings> = learnings
        .iter()
        .filter(|scope| !should_skip_noise_scope(scope, &linked_scopes))
        .collect();
    curated_scopes.sort_by(|a, b| {
        let ka = format!("{}/{}", a.workspace, a.project);
        let kb = format!("{}/{}", b.workspace, b.project);
        let key_a = (
            linked_scopes.contains(&ka),
            scope_durable_page_count(a),
            a.page_count,
            a.latest_activity_us,
        );
        let key_b = (
            linked_scopes.contains(&kb),
            scope_durable_page_count(b),
            b.page_count,
            b.latest_activity_us,
        );
        key_b.cmp(&key_a)
    });

    for scope in curated_scopes {
        if raw_nodes.len() >= MAX_GRAPH_NODES {
            break;
        }
        let scope_key = format!("{}/{}", scope.workspace, scope.project);
        let mut tooltip = format!(
            "Memória na máquina: {scope_key} · {} pág. · {} obs.",
            scope.page_count, scope.observation_count
        );
        if !scope.pasta.is_empty() {
            tooltip.push_str(&format!(" · {}", scope.pasta));
        }
        let scope_idx = add_node(
            &mut raw_nodes,
            &mut index,
            format!("mem:{scope_key}"),
            RawNode {
                label: scope_key.clone(),
                tooltip,
                href: graph_href(&scope.workspace, &scope.project),
                color: "#0ea5e9",
                kind: "Memória",
                group: scope_key.clone(),
            },
        );

        for ag in &scope.agentes {
            if ag.eq_ignore_ascii_case("Agente") {
                let ag_idx = add_node(
                    &mut raw_nodes,
                    &mut index,
                    "agext:agente".into(),
                    RawNode {
                        label: ag.clone(),
                        tooltip: format!("Agente na máquina: {ag}"),
                        href: project_href(&scope.workspace, &scope.project),
                        color: "#10b981",
                        kind: "Agente",
                        group: String::new(),
                    },
                );
                raw_edges.push((scope_idx, ag_idx));
            } else {
                let prov_key = canonical_llm_provider("", ag);
                let llm_idx = add_node(
                    &mut raw_nodes,
                    &mut index,
                    format!("llm:{prov_key}"),
                    RawNode {
                        label: ag.clone(),
                        tooltip: format!("LLM / CLI na máquina: {ag}"),
                        href: project_href(&scope.workspace, &scope.project),
                        color: "#eab308",
                        kind: "LLM",
                        group: String::new(),
                    },
                );
                llm_by_provider.entry(prov_key).or_insert(llm_idx);
                raw_edges.push((scope_idx, llm_idx));
            }
        }

        let mut durable_added = 0usize;
        let mut session_added = 0usize;
        for pg in &scope.pages {
            if raw_nodes.len() >= MAX_GRAPH_NODES {
                break;
            }
            if pg.path.starts_with("_lint/") {
                continue;
            }
            let is_session = pg.path.starts_with("sessions/");
            if is_session {
                if session_added >= 1 {
                    continue;
                }
                session_added += 1;
            } else {
                if durable_added >= 5 {
                    continue;
                }
                durable_added += 1;
            }
            let (kind, color) = classify_learning_kind(&pg.path);
            let pg_idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("pg:{scope_key}/{}", pg.path),
                RawNode {
                    label: pg.title.clone(),
                    tooltip: format!("[{kind}] {} ({scope_key})", pg.title),
                    href: page_href(&scope.workspace, &scope.project, &pg.path),
                    color,
                    kind,
                    group: scope_key.clone(),
                },
            );
            included_pages.insert(
                (
                    scope.workspace.clone(),
                    scope.project.clone(),
                    pg.path.clone(),
                ),
                pg_idx,
            );
            raw_edges.push((scope_idx, pg_idx));
        }

        if let Some(h) = scope.handoffs.iter().find(|h| !h.summary.trim().is_empty())
            && raw_nodes.len() < MAX_GRAPH_NODES
        {
            let h_idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("ho:{scope_key}:{}", h.created_at),
                RawNode {
                    label: h.summary.clone(),
                    tooltip: format!("[Handoff · {}] {} ({scope_key})", h.from_agent, h.summary),
                    href: format!(
                        "{}?tab=sessions",
                        project_href(&scope.workspace, &scope.project)
                    ),
                    color: "#f97316",
                    kind: "Handoff",
                    group: scope_key.clone(),
                },
            );
            raw_edges.push((scope_idx, h_idx));
        }

        let mut durable_sig_added = 0usize;
        let mut prompt_sig_added = 0usize;
        for (i, sig) in scope.signals.iter().enumerate() {
            if raw_nodes.len() >= MAX_GRAPH_NODES {
                break;
            }
            let is_prompt = sig.kind == "Prompt" || sig.kind == "Atividade";
            if is_prompt {
                if durable_added > 0 || durable_sig_added > 0 || prompt_sig_added >= 1 {
                    continue;
                }
                prompt_sig_added += 1;
            } else {
                if durable_sig_added >= 2 {
                    continue;
                }
                durable_sig_added += 1;
            }
            let s_idx = add_node(
                &mut raw_nodes,
                &mut index,
                format!("sig:{scope_key}:{}:{i}", sig.created_at),
                RawNode {
                    label: sig.title.clone(),
                    tooltip: format!(
                        "[{}] {} ({scope_key})",
                        sig.kind,
                        if sig.detail.is_empty() {
                            &sig.title
                        } else {
                            &sig.detail
                        }
                    ),
                    href: format!(
                        "{}?tab=sessions",
                        project_href(&scope.workspace, &scope.project)
                    ),
                    color: sig.color,
                    kind: sig.kind,
                    group: scope_key.clone(),
                },
            );
            raw_edges.push((scope_idx, s_idx));
        }
    }

    for (ag_idx, prov_key) in pending_agent_llm_links {
        if let Some(&llm_idx) = llm_by_provider.get(&prov_key) {
            raw_edges.push((ag_idx, llm_idx));
        }
    }

    // Adiciona links wiki explícitos entre páginas incluídas
    if !included_pages.is_empty() {
        let page_links: Vec<(String, String, String, String, String, String)> = state
            .reader
            .with_conn(|conn| {
                let mut stmt = conn.prepare(
                    "SELECT w1.name, pr1.name, p1.path, w2.name, pr2.name, p2.path \
                     FROM links l \
                     JOIN pages p1 ON p1.id = l.from_page_id \
                     JOIN workspaces w1 ON w1.id = p1.workspace_id \
                     JOIN projects pr1 ON pr1.id = p1.project_id \
                     JOIN pages p2 ON p2.id = l.to_page_id \
                     JOIN workspaces w2 ON w2.id = p2.workspace_id \
                     JOIN projects pr2 ON pr2.id = p2.project_id \
                     WHERE p1.is_latest = 1 AND p2.is_latest = 1 \
                     LIMIT 400",
                )?;
                let rows = stmt
                    .query_map([], |r| {
                        Ok((
                            r.get(0)?,
                            r.get(1)?,
                            r.get(2)?,
                            r.get(3)?,
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    })?
                    .filter_map(Result::ok)
                    .collect();
                Ok(rows)
            })
            .await
            .unwrap_or_default();
        for (w1, pr1, pa1, w2, pr2, pa2) in page_links {
            if let (Some(&a), Some(&b)) = (
                included_pages.get(&(w1, pr1, pa1)),
                included_pages.get(&(w2, pr2, pa2)),
            ) {
                raw_edges.push((a, b));
            }
        }
    }
    let coords = circular_layout(raw_nodes.len(), SVG_CX, SVG_CY, SVG_RADIUS);
    let svg_nodes: Vec<GraphSvgNode> = raw_nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (x, y) = coords[i];
            GraphSvgNode {
                href: n.href.clone(),
                tooltip: n.tooltip.clone(),
                label: truncate_label(&n.label, SVG_LABEL_CHARS),
                x: x.round() as i32,
                y: y.round() as i32,
                label_y: (y + 22.0).round() as i32,
                color: n.color,
                kind: n.kind,
                group: n.group.to_owned(),
            }
        })
        .collect();

    let mut drawn: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut svg_edges = Vec::new();
    let mut rows = Vec::new();
    for (from, to) in raw_edges {
        if from == to {
            continue;
        }
        let pair = if from <= to { (from, to) } else { (to, from) };
        if drawn.insert(pair) {
            svg_edges.push(svg_line(from, to, &coords[from], &coords[to]));
            rows.push(GraphEdgeRow {
                from_href: raw_nodes[from].href.clone(),
                from_label: format!("[{}] {}", raw_nodes[from].kind, raw_nodes[from].label),
                to_href: raw_nodes[to].href.clone(),
                to_label: format!("[{}] {}", raw_nodes[to].kind, raw_nodes[to].label),
            });
        }
    }
    (svg_nodes, svg_edges, rows)
}

type ScopeContext = (
    Vec<String>,
    Vec<crate::routes::learnings::LearnedHandoff>,
    Vec<crate::routes::learnings::LearnedSignal>,
    Vec<(String, String)>,
);

fn render_project(
    i18n: &ai_memory_core::i18n::Localizer,
    workspace: &str,
    project: &str,
    graph: LinkGraph,
    context: &ScopeContext,
) -> Result<Html<String>, StatusCode> {
    let (agentes, handoffs, signals, entities) = context;
    let has_extras =
        !agentes.is_empty() || !handoffs.is_empty() || !signals.is_empty() || !entities.is_empty();
    let (svg_nodes, svg_edges, rows) = if !has_extras {
        let (nodes, edges) = layout_pages(workspace, project, &graph);
        let rows = graph
            .edges
            .iter()
            .map(|edge| GraphEdgeRow {
                from_href: page_href(workspace, project, &edge.from_path),
                from_label: edge.from_path.clone(),
                to_href: page_href(workspace, project, &edge.to_path),
                to_label: edge.to_path.clone(),
            })
            .collect();
        (nodes, edges, rows)
    } else {
        build_project_scope_graph(
            workspace, project, &graph, agentes, handoffs, signals, entities,
        )
    };
    GraphView {
        i18n: i18n.clone(),
        is_project: true,
        workspace: workspace.to_owned(),
        project: project.to_owned(),
        project_href: project_href(workspace, project),
        heading: format!("{workspace}/{project} link graph"),
        blurb: "Páginas compiladas, entidades, agentes, handoffs e aprendizados capturados neste projeto."
            .into(),
        empty_message: "No pages in this project yet.".into(),
        truncated: graph.truncated,
        shown: svg_nodes.len(),
        node_cap: PROJECT_LINK_GRAPH_MAX_NODES,
        svg_nodes,
        svg_edges,
        rows,
        project_graphs: Vec::new(),
        has_estacao_nodes: has_extras,
    }
    .render()
    .map(Html)
    .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
}

fn build_project_scope_graph(
    workspace: &str,
    project: &str,
    graph: &LinkGraph,
    agentes: &[String],
    handoffs: &[crate::routes::learnings::LearnedHandoff],
    signals: &[crate::routes::learnings::LearnedSignal],
    entities: &[(String, String)],
) -> (Vec<GraphSvgNode>, Vec<GraphSvgEdge>, Vec<GraphEdgeRow>) {
    struct LocalNode {
        href: String,
        tooltip: String,
        label: String,
        color: &'static str,
        kind: &'static str,
        group: &'static str,
    }

    let mut nodes: Vec<LocalNode> = Vec::new();
    let mut page_index: BTreeMap<&str, usize> = BTreeMap::new();
    for node in &graph.nodes {
        let idx = nodes.len();
        page_index.insert(node.path.as_str(), idx);
        let (kind, color) = classify_learning_kind(&node.path);
        let group = if kind == "Sessão" {
            "Sessões e Handoffs"
        } else {
            "Conhecimento"
        };
        nodes.push(LocalNode {
            href: page_href(workspace, project, &node.path),
            tooltip: format!("[{kind}] {} — {}", node.title, node.path),
            label: node.title.clone(),
            color,
            kind,
            group,
        });
    }

    let hub_idx = nodes.len();
    let proj_href = project_href(workspace, project);
    nodes.push(LocalNode {
        href: proj_href.clone(),
        tooltip: format!("Projeto: {workspace}/{project}"),
        label: format!("{workspace}/{project}"),
        color: "#0ea5e9",
        kind: "Projeto",
        group: "Núcleo",
    });

    let mut agent_index: BTreeMap<String, usize> = BTreeMap::new();
    let mut raw_edges: Vec<(usize, usize)> = Vec::new();
    for ag in agentes {
        let idx = nodes.len();
        agent_index.insert(ag.to_lowercase(), idx);
        let is_generic = ag.eq_ignore_ascii_case("Agente");
        let (kind, color, group, tooltip) = if is_generic {
            (
                "Agente",
                "#10b981",
                "Agentes",
                format!("Agente na máquina: {ag}"),
            )
        } else {
            (
                "LLM",
                "#eab308",
                "LLMs",
                format!("LLM / CLI na máquina: {ag}"),
            )
        };
        nodes.push(LocalNode {
            href: format!("{proj_href}?tab=sessions"),
            tooltip,
            label: ag.clone(),
            color,
            kind,
            group,
        });
        raw_edges.push((hub_idx, idx));
    }

    for &p_idx in page_index.values() {
        raw_edges.push((hub_idx, p_idx));
    }

    for edge in &graph.edges {
        if let (Some(&a), Some(&b)) = (
            page_index.get(edge.from_path.as_str()),
            page_index.get(edge.to_path.as_str()),
        ) && a != b
        {
            raw_edges.push((a, b));
        }
    }

    let mut ent_index: BTreeMap<String, usize> = BTreeMap::new();
    for (ent_name, page_path) in entities {
        if let Some(&p_idx) = page_index.get(page_path.as_str()) {
            let e_idx = *ent_index.entry(ent_name.clone()).or_insert_with(|| {
                let idx = nodes.len();
                nodes.push(LocalNode {
                    href: proj_href.clone(),
                    tooltip: format!("Entidade / conceito: {ent_name}"),
                    label: ent_name.clone(),
                    color: "#14b8a6",
                    kind: "Entidade",
                    group: "Entidades",
                });
                idx
            });
            raw_edges.push((e_idx, p_idx));
        }
    }

    for h in handoffs.iter().take(8) {
        let idx = nodes.len();
        nodes.push(LocalNode {
            href: format!("{proj_href}?tab=sessions"),
            tooltip: format!("[Handoff · {}] {}", h.from_agent, h.summary),
            label: h.summary.clone(),
            color: "#f97316",
            kind: "Handoff",
            group: "Sessões e Handoffs",
        });
        raw_edges.push((hub_idx, idx));
        if let Some(&ag_idx) = agent_index.get(&h.from_agent.to_lowercase()) {
            raw_edges.push((ag_idx, idx));
        }
    }

    for sig in signals.iter().take(12) {
        let idx = nodes.len();
        let group = if sig.kind == "Prompt" || sig.kind == "Atividade" {
            "Sessões e Handoffs"
        } else {
            "Conhecimento"
        };
        nodes.push(LocalNode {
            href: format!("{proj_href}?tab=sessions"),
            tooltip: format!(
                "[{}] {}",
                sig.kind,
                if sig.detail.is_empty() {
                    &sig.title
                } else {
                    &sig.detail
                }
            ),
            label: sig.title.clone(),
            color: sig.color,
            kind: sig.kind,
            group,
        });
        raw_edges.push((hub_idx, idx));
        if !sig.agent.is_empty()
            && let Some(&ag_idx) = agent_index.get(&sig.agent.to_lowercase())
        {
            raw_edges.push((ag_idx, idx));
        }
    }

    let coords = circular_layout(nodes.len(), SVG_CX, SVG_CY, SVG_RADIUS);
    let svg_nodes = nodes
        .iter()
        .enumerate()
        .map(|(i, n)| {
            let (x, y) = coords[i];
            GraphSvgNode {
                href: n.href.clone(),
                tooltip: n.tooltip.clone(),
                label: truncate_label(&n.label, SVG_LABEL_CHARS),
                x: x.round() as i32,
                y: y.round() as i32,
                label_y: (y + 22.0).round() as i32,
                color: n.color,
                kind: n.kind,
                group: n.group.to_owned(),
            }
        })
        .collect();

    let mut drawn: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut svg_edges = Vec::new();
    for (a, b) in raw_edges {
        if a == b {
            continue;
        }
        let pair = if a <= b { (a, b) } else { (b, a) };
        if drawn.insert(pair) {
            svg_edges.push(svg_line(a, b, &coords[a], &coords[b]));
        }
    }

    let mut rows: Vec<GraphEdgeRow> = graph
        .edges
        .iter()
        .map(|edge| GraphEdgeRow {
            from_href: page_href(workspace, project, &edge.from_path),
            from_label: edge.from_path.clone(),
            to_href: page_href(workspace, project, &edge.to_path),
            to_label: edge.to_path.clone(),
        })
        .collect();
    if rows.is_empty() {
        for edge in &svg_edges {
            rows.push(GraphEdgeRow {
                from_href: nodes[edge.from_idx].href.clone(),
                from_label: format!(
                    "[{}] {}",
                    nodes[edge.from_idx].kind, nodes[edge.from_idx].label
                ),
                to_href: nodes[edge.to_idx].href.clone(),
                to_label: format!("[{}] {}", nodes[edge.to_idx].kind, nodes[edge.to_idx].label),
            });
        }
    }
    (svg_nodes, svg_edges, rows)
}

fn aggregate_projects(
    edges: &[CrossProjectEdge],
) -> (Vec<GraphSvgNode>, Vec<GraphSvgEdge>, Vec<GraphEdgeRow>) {
    let mut projects: BTreeSet<(String, String)> = BTreeSet::new();
    for edge in edges {
        projects.insert((edge.from_workspace.clone(), edge.from_project.clone()));
        projects.insert((edge.to_workspace.clone(), edge.to_project.clone()));
    }
    let list: Vec<(String, String)> = projects.into_iter().collect();
    let coords = circular_layout(list.len(), SVG_CX, SVG_CY, SVG_RADIUS);
    let mut index: BTreeMap<(String, String), usize> = BTreeMap::new();
    let svg_nodes: Vec<GraphSvgNode> = list
        .iter()
        .enumerate()
        .map(|(i, (workspace, project))| {
            index.insert((workspace.clone(), project.clone()), i);
            let (x, y) = coords[i];
            let full = format!("{workspace}/{project}");
            GraphSvgNode {
                href: graph_href(workspace, project),
                tooltip: full.clone(),
                label: truncate_label(&full, SVG_LABEL_CHARS),
                x: x.round() as i32,
                y: y.round() as i32,
                label_y: (y + 22.0).round() as i32,
                color: "#2563eb",
                kind: "Projeto",
                group: String::new(),
            }
        })
        .collect();

    let mut drawn: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut svg_edges = Vec::new();
    for edge in edges {
        let Some(&from) = index.get(&(edge.from_workspace.clone(), edge.from_project.clone()))
        else {
            continue;
        };
        let Some(&to) = index.get(&(edge.to_workspace.clone(), edge.to_project.clone())) else {
            continue;
        };
        let pair = if from <= to { (from, to) } else { (to, from) };
        if from != to && drawn.insert(pair) {
            svg_edges.push(svg_line(from, to, &coords[from], &coords[to]));
        }
    }

    let rows = edges
        .iter()
        .map(|edge| GraphEdgeRow {
            from_href: page_href(&edge.from_workspace, &edge.from_project, &edge.from_path),
            from_label: format!(
                "{}/{}:{}",
                edge.from_workspace, edge.from_project, edge.from_path
            ),
            to_href: page_href(&edge.to_workspace, &edge.to_project, &edge.to_path),
            to_label: format!("{}/{}:{}", edge.to_workspace, edge.to_project, edge.to_path),
        })
        .collect();
    (svg_nodes, svg_edges, rows)
}

fn layout_pages(
    workspace: &str,
    project: &str,
    graph: &LinkGraph,
) -> (Vec<GraphSvgNode>, Vec<GraphSvgEdge>) {
    let coords = circular_layout(graph.nodes.len(), SVG_CX, SVG_CY, SVG_RADIUS);
    let mut index: BTreeMap<&str, usize> = BTreeMap::new();
    let svg_nodes: Vec<GraphSvgNode> = graph
        .nodes
        .iter()
        .enumerate()
        .map(|(i, node)| {
            index.insert(node.path.as_str(), i);
            let (x, y) = coords[i];
            let (kind, color) = classify_learning_kind(&node.path);
            GraphSvgNode {
                href: page_href(workspace, project, &node.path),
                tooltip: format!("[{kind}] {} — {}", node.title, node.path),
                label: truncate_label(&node.title, SVG_LABEL_CHARS),
                x: x.round() as i32,
                y: y.round() as i32,
                label_y: (y + 22.0).round() as i32,
                color,
                kind,
                group: String::new(),
            }
        })
        .collect();
    let svg_edges = graph
        .edges
        .iter()
        .filter_map(|edge| {
            let from = *index.get(edge.from_path.as_str())?;
            let to = *index.get(edge.to_path.as_str())?;
            if from == to {
                return None;
            }
            Some(svg_line(from, to, &coords[from], &coords[to]))
        })
        .collect();
    (svg_nodes, svg_edges)
}

fn svg_line(from_idx: usize, to_idx: usize, from: &(f64, f64), to: &(f64, f64)) -> GraphSvgEdge {
    GraphSvgEdge {
        from_idx,
        to_idx,
        x1: from.0.round() as i32,
        y1: from.1.round() as i32,
        x2: to.0.round() as i32,
        y2: to.1.round() as i32,
    }
}

/// Place `n` points evenly around a circle, starting at the top.
#[must_use]
pub(crate) fn circular_layout(n: usize, cx: f64, cy: f64, radius: f64) -> Vec<(f64, f64)> {
    match n {
        0 => Vec::new(),
        1 => vec![(cx, cy)],
        _ => (0..n)
            .map(|i| {
                let angle =
                    std::f64::consts::TAU * (i as f64) / (n as f64) - std::f64::consts::FRAC_PI_2;
                (cx + radius * angle.cos(), cy + radius * angle.sin())
            })
            .collect(),
    }
}

fn truncate_label(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let taken: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{taken}…")
    } else {
        taken
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn circular_layout_is_empty_for_zero_and_centred_for_one() {
        assert!(circular_layout(0, 400.0, 400.0, 300.0).is_empty());
        assert_eq!(
            circular_layout(1, 400.0, 400.0, 300.0),
            vec![(400.0, 400.0)]
        );
    }

    #[test]
    fn circular_layout_starts_at_the_top() {
        let pts = circular_layout(4, 0.0, 0.0, 10.0);
        assert_eq!(pts.len(), 4);
        assert!((pts[0].0 - 0.0).abs() < 1e-9);
        assert!((pts[0].1 + 10.0).abs() < 1e-9);
    }

    #[test]
    fn truncate_label_keeps_short_text_and_ellipsises_long() {
        assert_eq!(truncate_label("short", 24), "short");
        assert_eq!(
            truncate_label("abcdefghijklmnopqrstuvwxyz", 24)
                .chars()
                .count(),
            25
        );
        assert!(truncate_label("abcdefghijklmnopqrstuvwxyz", 24).ends_with('…'));
    }

    #[test]
    fn scratch_scope_filter_drops_temporary_empty_projects_and_keeps_durable_ones() {
        use crate::routes::learnings::{LearnedPage, ScopeLearnings};

        let make_scope = |project: &str, pages: Vec<&str>, obs: u64| ScopeLearnings {
            workspace: "default".into(),
            project: project.into(),
            pasta: String::new(),
            agentes: vec!["Codex".into()],
            page_count: pages.len() as u64,
            observation_count: obs,
            session_count: 1,
            handoff_count: 0,
            latest_activity_us: 100,
            pages: pages
                .into_iter()
                .map(|p| LearnedPage {
                    path: p.into(),
                    title: p.into(),
                    excerpt: String::new(),
                    updated_at: 100,
                    kind: "Nota",
                })
                .collect(),
            handoffs: Vec::new(),
            signals: Vec::new(),
        };

        let linked = BTreeSet::from(["default/scratch-linked".to_owned()]);
        assert!(should_skip_noise_scope(
            &make_scope("scratch-2026-12-01", vec!["sessions/1.md"], 15),
            &linked
        ));
        assert!(should_skip_noise_scope(
            &make_scope("fa", vec![], 12),
            &linked
        ));
        assert!(!should_skip_noise_scope(
            &make_scope("scratch-2026-12-01", vec!["decisions/d1.md"], 15),
            &linked
        ));
        assert!(!should_skip_noise_scope(
            &make_scope("scratch-linked", vec![], 1),
            &linked
        ));
        assert!(!should_skip_noise_scope(
            &make_scope("portaria", vec!["concepts/c1.md"], 20),
            &linked
        ));
    }

    #[test]
    fn direct_llm_and_agent_roles_are_separated_cleanly() {
        use crate::estacao::estado::Agente;

        let llm_cli = Agente {
            id: "ag1".into(),
            nome: "Codex".into(),
            papel: "Assistente Geral".into(),
            funcao: String::new(),
            fornecedor: "codex".into(),
            ..Agente::default()
        };
        let team_agent = Agente {
            id: "ag2".into(),
            nome: "Pensador".into(),
            papel: String::new(),
            funcao: "pensador".into(),
            fornecedor: "claude".into(),
            ..Agente::default()
        };
        let custom_agent = Agente {
            id: "ag3".into(),
            nome: "Auditor Rust".into(),
            papel: "Especialista em Segurança".into(),
            funcao: String::new(),
            fornecedor: "claude".into(),
            ..Agente::default()
        };

        assert!(is_direct_llm(&llm_cli));
        assert!(!is_direct_llm(&team_agent));
        assert!(!is_direct_llm(&custom_agent));
        assert_eq!(
            canonical_llm_provider("antigravity-cli", "Antigravity"),
            "antigravity"
        );
        assert_eq!(canonical_llm_provider("", "Antigravity CLI"), "antigravity");
        assert_eq!(canonical_llm_provider("", "Claude Code"), "claude");

        let empty_graph = LinkGraph {
            nodes: Vec::new(),
            edges: Vec::new(),
            truncated: false,
        };
        let (nodes, _, _) = build_project_scope_graph(
            "default",
            "app",
            &empty_graph,
            &["Codex".into(), "Agente".into()],
            &[],
            &[],
            &[],
        );
        let codex_node = nodes.iter().find(|n| n.label == "Codex").unwrap();
        let generic_node = nodes.iter().find(|n| n.label == "Agente").unwrap();
        assert_eq!(codex_node.kind, "LLM");
        assert_eq!(codex_node.group, "LLMs");
        assert_eq!(generic_node.kind, "Agente");
        assert_eq!(generic_node.group, "Agentes");
    }
}
