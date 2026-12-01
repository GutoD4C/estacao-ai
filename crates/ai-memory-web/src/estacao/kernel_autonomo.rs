//! Diagnóstico contínuo de uso, detecção de repetições, otimização autônoma e entrega de relatórios.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::estado::{Estado, Mensagem, Projeto, RelatorioKernel, agora, eh_conversa, estacao};
use super::llm_geral::{UsoNucleo, chamar_llm_geral, extrair_json_bruto};
use super::processo::expandir_home;
use super::unificacao::{registrar_pagina_wiki, slugificar};
use crate::state::WebState;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct PadraoRepetido {
    pub assinatura: String,
    pub ocorrencias: usize,
    /// `codigo`, `uso` ou `conversa`.
    pub origem: String,
    pub arquivos: Vec<String>,
    pub sugestao: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct DiagnosticoRepeticoes {
    pub projeto_id: String,
    pub projeto_nome: String,
    pub pasta: String,
    pub escopo: String,
    pub score: usize,
    pub padroes: Vec<PadraoRepetido>,
    pub arquivos_candidatos: Vec<String>,
    pub resumo: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct AprendizadoExtraido {
    pub categoria: String,
    pub titulo: String,
    pub conteudo: String,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct ResultadoOtimizacao {
    pub ok: bool,
    pub projeto_id: String,
    pub projeto_nome: String,
    pub arquivos_alterados: Vec<String>,
    pub resumo: String,
    pub relatorio_id: Option<String>,
    pub aprendizados: Vec<AprendizadoExtraido>,
    pub tokens_gastos: u64,
}

#[derive(Deserialize)]
struct PlanoOtimizacaoLlm {
    #[serde(default)]
    resumo: String,
    #[serde(default)]
    resposta: String,
    #[serde(default)]
    confirmacao: String,
    #[serde(default)]
    acoes: Vec<EdicaoArquivo>,
    #[serde(default)]
    aprendizados: Vec<AprendizadoSpec>,
}

#[derive(Deserialize)]
struct EdicaoArquivo {
    arquivo: String,
    #[serde(default)]
    buscar: String,
    #[serde(default)]
    substituir: String,
    #[serde(default)]
    criar: String,
    #[serde(default)]
    motivo: String,
}

#[derive(Deserialize)]
struct AprendizadoSpec {
    #[serde(default)]
    categoria: String,
    titulo: String,
    #[serde(default)]
    conteudo: String,
}

fn extensao_codigo_suportada(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()),
        Some(
            "rs" | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "mjs"
                | "py"
                | "go"
                | "java"
                | "lua"
                | "sql"
                | "cs"
                | "rb"
                | "php"
        )
    )
}

fn deve_ignorar_dir(nome: &str) -> bool {
    matches!(
        nome,
        ".git" | "target" | "node_modules" | "dist" | "build" | ".next" | ".venv" | "vendor"
    )
}

fn coletar_arquivos_codigo(raiz: &Path, out: &mut Vec<PathBuf>, limite: usize) {
    if out.len() >= limite {
        return;
    }
    let Ok(entries) = std::fs::read_dir(raiz) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limite {
            break;
        }
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.is_dir() {
            if let Some(nome) = path.file_name().and_then(|n| n.to_str())
                && !deve_ignorar_dir(nome)
            {
                coletar_arquivos_codigo(&path, out, limite);
            }
        } else if meta.is_file() && meta.len() <= 256 * 1024 && extensao_codigo_suportada(&path) {
            out.push(path);
        }
    }
}

/// Procura janelas de 3 linhas de código não-triviais repetidas em uma pasta de projeto.
fn detectar_blocos_repetidos_em_pasta(pasta_raw: &str) -> Vec<PadraoRepetido> {
    let limpa = pasta_raw.trim();
    if limpa.is_empty() {
        return Vec::new();
    }
    let raiz = expandir_home(limpa);
    if !raiz.is_dir() {
        return Vec::new();
    }
    let mut arquivos = Vec::new();
    coletar_arquivos_codigo(&raiz, &mut arquivos, 80);

    let mut blocos: BTreeMap<String, (usize, HashSet<String>)> = BTreeMap::new();
    for arq in arquivos {
        let Ok(conteudo) = std::fs::read_to_string(&arq) else {
            continue;
        };
        let rel = arq
            .strip_prefix(&raiz)
            .unwrap_or(&arq)
            .to_string_lossy()
            .into_owned();
        let linhas: Vec<String> = conteudo
            .lines()
            .map(str::trim)
            .filter(|l| {
                !l.is_empty()
                    && l.len() >= 12
                    && !l.starts_with("//")
                    && !l.starts_with('#')
                    && !l.starts_with("import ")
                    && !l.starts_with("use ")
            })
            .map(str::to_owned)
            .collect();
        for janela in linhas.windows(3) {
            let chave = janela.join("\n");
            let entry = blocos.entry(chave).or_insert_with(|| (0, HashSet::new()));
            entry.0 += 1;
            entry.1.insert(rel.clone());
        }
    }

    let mut achados: Vec<(usize, String, Vec<String>)> = blocos
        .into_iter()
        .filter(|(_, (qtd, _))| *qtd >= 2)
        .map(|(sig, (qtd, arqs))| {
            let mut lista: Vec<String> = arqs.into_iter().collect();
            lista.sort();
            (qtd, sig, lista)
        })
        .collect();
    achados.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    achados
        .into_iter()
        .take(5)
        .map(|(qtd, sig, arqs)| PadraoRepetido {
            assinatura: sig
                .lines()
                .next()
                .unwrap_or("bloco repetido")
                .chars()
                .take(120)
                .collect(),
            ocorrencias: qtd,
            origem: "codigo".into(),
            arquivos: arqs,
            sugestao: "Extrair helper ou módulo compartilhado para eliminar lógica duplicada."
                .into(),
        })
        .collect()
}

fn detectar_repeticoes_em_mensagens(estado: &Estado, projeto_id: &str) -> Vec<PadraoRepetido> {
    let mut contagem: BTreeMap<String, usize> = BTreeMap::new();
    for m in &estado.mensagens {
        if m.projeto != projeto_id || m.autor == "sistema" {
            continue;
        }
        let normal = m
            .texto
            .to_lowercase()
            .split_whitespace()
            .take(12)
            .collect::<Vec<_>>()
            .join(" ");
        if normal.len() >= 18 {
            *contagem.entry(normal).or_insert(0) += 1;
        }
    }
    contagem
        .into_iter()
        .filter(|(_, qtd)| *qtd >= 2)
        .take(4)
        .map(|(frase, qtd)| PadraoRepetido {
            assinatura: frase,
            ocorrencias: qtd,
            origem: "conversa".into(),
            arquivos: Vec::new(),
            sugestao: "Padronizar decisão/regra permanente para evitar retrabalho recorrente."
                .into(),
        })
        .collect()
}

/// Analisa uso no SQLite, conversas e arquivos da pasta para detectar repetições em um projeto.
pub(crate) async fn detectar_repeticoes_projeto(
    state: &WebState,
    projeto_id: &str,
) -> Option<DiagnosticoRepeticoes> {
    let est = estacao(state);
    let snapshot = est.estado.lock().await.clone();
    let proj = snapshot.projeto(projeto_id)?.clone();

    let mut padroes = detectar_blocos_repetidos_em_pasta(&proj.pasta);
    padroes.extend(detectar_repeticoes_em_mensagens(&snapshot, &proj.id));

    // Consulta observações repetidas (comandos/arquivos mais recorrentes) no SQLite do escopo.
    if let Some((ws, nome_proj)) = proj.memoria.trim().split_once('/')
        && let Ok(scope) =
            crate::routes::resolve_read_scope(state, None, ws.trim(), nome_proj.trim()).await
    {
        let scope_id = scope.project_id;
        let obs_rep: Vec<(String, usize)> = state
            .reader
            .with_conn(move |conn| {
                let mut stmt = conn.prepare(
                    "SELECT COALESCE(NULLIF(file_path, ''), kind), COUNT(*) as c \
                     FROM observations \
                     WHERE project_id = ?1 \
                     GROUP BY 1 HAVING c >= 3 \
                     ORDER BY c DESC LIMIT 5",
                )?;
                let rows = stmt.query_map(rusqlite::params![scope_id.as_bytes()], |r| {
                    Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as usize))
                })?;
                Ok(rows.filter_map(Result::ok).collect())
            })
            .await
            .unwrap_or_default();
        for (chave, qtd) in obs_rep {
            padroes.push(PadraoRepetido {
                assinatura: format!("Atividade recorrente: {chave}"),
                ocorrencias: qtd,
                origem: "uso".into(),
                arquivos: vec![chave],
                sugestao: "Automatizar ou consolidar rotina frequentemente tocada pelos agentes."
                    .into(),
            });
        }
    }

    let mut arquivos_candidatos: Vec<String> = Vec::new();
    for p in &padroes {
        for a in &p.arquivos {
            if !arquivos_candidatos.contains(a) {
                arquivos_candidatos.push(a.clone());
            }
        }
    }
    let score: usize = padroes.iter().map(|p| p.ocorrencias).sum();
    let resumo = if padroes.is_empty() {
        format!("Nenhuma repetição relevante encontrada em '{}'.", proj.nome)
    } else {
        format!(
            "{} padrão(ões) repetido(s) em '{}' (score={score}).",
            padroes.len(),
            proj.nome
        )
    };

    Some(DiagnosticoRepeticoes {
        projeto_id: proj.id,
        projeto_nome: proj.nome,
        pasta: proj.pasta,
        escopo: proj.memoria,
        score,
        padroes,
        arquivos_candidatos,
        resumo,
    })
}

/// Garante que o caminho relativo permaneça estritamente dentro de `raiz` (sem traversal).
fn resolver_arquivo_confinado(raiz: &Path, relativo: &str) -> Option<PathBuf> {
    let clean = relativo.trim().trim_start_matches("./");
    if clean.is_empty() || Path::new(clean).is_absolute() {
        return None;
    }
    let canon_raiz = std::fs::canonicalize(raiz).ok()?;
    let candidato = canon_raiz.join(clean);
    let canon_cand = std::fs::canonicalize(&candidato).ok()?;
    canon_cand.starts_with(&canon_raiz).then_some(canon_cand)
}

/// Garante que um novo arquivo relativo permaneça estritamente dentro de `raiz` (sem traversal).
fn resolver_arquivo_para_criar(raiz: &Path, relativo: &str) -> Option<PathBuf> {
    let clean = relativo.trim().trim_start_matches("./");
    if clean.is_empty() {
        return None;
    }
    let rel_path = Path::new(clean);
    if rel_path.is_absolute()
        || !rel_path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let canon_raiz = std::fs::canonicalize(raiz).ok()?;
    let mut parent = canon_raiz.clone();
    for parte in rel_path.parent()?.components() {
        parent.push(parte.as_os_str());
        match std::fs::create_dir(&parent) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(_) => return None,
        }
        parent = parent.canonicalize().ok()?;
        if !parent.starts_with(&canon_raiz) || !parent.is_dir() {
            return None;
        }
    }
    Some(parent.join(rel_path.file_name()?))
}

fn aplicar_edicoes_confinadas(raiz: &Path, edicoes: &[EdicaoArquivo]) -> Vec<String> {
    let mut alterados = Vec::new();
    for ed in edicoes {
        if !ed.criar.trim().is_empty() && ed.buscar.is_empty() {
            if let Some(abs) = resolver_arquivo_para_criar(raiz, &ed.arquivo)
                && let Ok(mut arquivo) = std::fs::File::create_new(&abs)
                && std::io::Write::write_all(&mut arquivo, ed.criar.as_bytes()).is_ok()
            {
                alterados.push(ed.arquivo.clone());
            }
            continue;
        }
        if ed.buscar.is_empty() || ed.buscar == ed.substituir {
            continue;
        }
        let Some(abs) = resolver_arquivo_confinado(raiz, &ed.arquivo) else {
            continue;
        };
        let Ok(atual) = std::fs::read_to_string(&abs) else {
            continue;
        };
        if !atual.contains(&ed.buscar) {
            continue;
        }
        let novo = atual.replacen(&ed.buscar, &ed.substituir, 1);
        if novo != atual && std::fs::write(&abs, novo).is_ok() {
            alterados.push(ed.arquivo.clone());
        }
    }
    alterados
}

fn coletar_contexto_pasta(
    pasta_raw: &str,
    arquivos_prioritarios: &[String],
) -> (Option<PathBuf>, String) {
    let limpa = pasta_raw.trim();
    if limpa.is_empty() {
        return (None, String::new());
    }
    let p = expandir_home(limpa);
    if !p.is_dir() {
        return (None, String::new());
    }
    let mut usados = HashSet::new();
    let mut contexto_codigo = String::new();
    for rel in arquivos_prioritarios.iter().take(4) {
        if usados.insert(rel.clone())
            && let Some(abs) = resolver_arquivo_confinado(&p, rel)
            && let Ok(txt) = std::fs::read_to_string(&abs)
        {
            let trecho: String = txt.chars().take(2400).collect();
            contexto_codigo.push_str(&format!("\n--- Arquivo: {rel} ---\n{trecho}\n"));
        }
    }
    if usados.len() < 3 {
        let mut extras = Vec::new();
        coletar_arquivos_codigo(&p, &mut extras, 12);
        for abs in extras {
            let rel = abs
                .strip_prefix(&p)
                .unwrap_or(&abs)
                .to_string_lossy()
                .into_owned();
            if usados.len() >= 4 {
                break;
            }
            if usados.insert(rel.clone())
                && let Ok(txt) = std::fs::read_to_string(&abs)
            {
                let trecho: String = txt.chars().take(1800).collect();
                contexto_codigo.push_str(&format!("\n--- Arquivo: {rel} ---\n{trecho}\n"));
            }
        }
    }
    (Some(p), contexto_codigo)
}

fn projeto_ocupado_manual(e: &Estado, projeto_id: &str) -> bool {
    e.mensagens
        .iter()
        .any(|m| m.projeto == projeto_id && m.estado == "pensando")
        || e.tarefas
            .iter()
            .any(|t| t.projeto == projeto_id && t.status == "executando")
}

/// Executa otimização autônoma em um projeto (diretamente na pasta quando houver código) e entrega relatório.
pub(crate) async fn otimizar_projeto_autonomo(
    state: &WebState,
    projeto_id: &str,
    diag: &DiagnosticoRepeticoes,
    gasto_ciclo: &mut u64,
) -> Result<ResultadoOtimizacao, String> {
    let est = estacao(state);
    let proj: Projeto = {
        let e = est.estado.lock().await;
        let Some(p) = e.projeto(projeto_id) else {
            return Err(format!("Projeto '{projeto_id}' não encontrado."));
        };
        if !p.nucleo.aguardando_confirmacao.is_empty() {
            return Err("Aguardando confirmação do usuário.".into());
        }
        if projeto_ocupado_manual(&e, projeto_id) {
            return Err("Projeto em execução manual no momento; otimização adiada.".into());
        }
        p.clone()
    };

    let (pasta_expandida, contexto_codigo) =
        coletar_contexto_pasta(&proj.pasta, &diag.arquivos_candidatos);
    let diretriz = if proj.objetivo_inicial.trim().is_empty() {
        "(sem diretriz inicial registrada; priorizar qualidade e eliminação de repetições)"
            .to_owned()
    } else {
        proj.objetivo_inicial.trim().to_owned()
    };

    let prompt = format!(
        "Você é o Núcleo Autônomo (.lua) dedicado exclusivamente ao projeto '{}'.\n\
         Primeira diretriz/objetivo do usuário neste projeto:\n{}\n\
         Diagnóstico de repetições e uso encontrado:\n{}\n{}\n\
         Proponha otimizações concretas alinhadas ao objetivo do projeto e execute diretamente. Quando houver código-fonte anexado, forneça edições exatas \
         de string (buscar -> substituir) ou criação de arquivo (`criar`) para eliminar repetições e resolver melhorias por conta própria.\n\
         Responda SOMENTE JSON válido no formato:\n\
         {{\"resumo\":\"O que foi otimizado\",\"acoes\":[{{\"arquivo\":\"caminho/relativo\",\"buscar\":\"trecho exato\",\"substituir\":\"trecho otimizado\",\"criar\":\"\",\"motivo\":\"por quê\"}}],\"aprendizados\":[{{\"categoria\":\"concepts\",\"titulo\":\"Título curto\",\"conteudo\":\"Lição aprendida ligada ao projeto\"}}]}}",
        proj.nome,
        diretriz,
        serde_json::to_string_pretty(&diag.padroes).unwrap_or_default(),
        contexto_codigo
    );

    let mut tokens_gastos = 0u64;
    let mut arquivos_alterados = Vec::new();
    let mut resumo_llm = String::new();
    let mut aprendizados_saida: Vec<AprendizadoExtraido> = Vec::new();
    let mut llm_usada = String::from("kernel-deterministico");

    if let Ok(resp) = chamar_llm_geral(
        state,
        Some(&proj.id),
        &prompt,
        &proj.pasta,
        UsoNucleo::Otimizacao,
        gasto_ciclo,
    )
    .await
    {
        tokens_gastos = resp.tokens;
        llm_usada = resp.chave_modelo;
        if let Some(json) = extrair_json_bruto(&resp.texto)
            && let Ok(plano) = serde_json::from_value::<PlanoOtimizacaoLlm>(json)
        {
            resumo_llm = plano.resumo.trim().to_owned();
            if let Some(raiz) = &pasta_expandida {
                arquivos_alterados = aplicar_edicoes_confinadas(raiz, &plano.acoes);
            }
            for ed in &plano.acoes {
                if !ed.motivo.trim().is_empty() && arquivos_alterados.contains(&ed.arquivo) {
                    resumo_llm.push_str(&format!(" [{}: {}]", ed.arquivo, ed.motivo.trim()));
                }
            }
            for ap in plano.aprendizados {
                let cat = match ap.categoria.trim() {
                    "decisions" | "gotchas" | "_rules" | "concepts" => {
                        ap.categoria.trim().to_owned()
                    }
                    _ => "concepts".into(),
                };
                aprendizados_saida.push(AprendizadoExtraido {
                    categoria: cat,
                    titulo: ap.titulo,
                    conteudo: ap.conteudo,
                });
            }
        } else if !resp.texto.trim().is_empty() {
            resumo_llm = resp.texto.chars().take(600).collect();
        }
    }

    if resumo_llm.is_empty() {
        resumo_llm = if arquivos_alterados.is_empty() {
            format!(
                "Diagnóstico autônomo concluído em '{}': {}. Padrões consolidados na base de aprendizados.",
                proj.nome, diag.resumo
            )
        } else {
            format!(
                "Otimização autônoma aplicada em {} arquivo(s) de '{}': {}.",
                arquivos_alterados.len(),
                proj.nome,
                arquivos_alterados.join(", ")
            )
        };
    }

    if aprendizados_saida.is_empty() {
        let primeiro_padrao = diag
            .padroes
            .first()
            .map(|p| p.assinatura.clone())
            .unwrap_or_else(|| "estrutura do projeto".into());
        aprendizados_saida.push(AprendizadoExtraido {
            categoria: "concepts".into(),
            titulo: format!("Otimização recorrente em {}", proj.nome),
            conteudo: format!("{resumo_llm}\n\nFoco detectado: {primeiro_padrao}"),
        });
    }

    let escopo = if proj.memoria.trim().is_empty() {
        format!("default/{}", slugificar(&proj.nome))
    } else {
        proj.memoria.clone()
    };

    let ts = agora();
    let detalhes_md = format!(
        "# Relatório Autônomo de Otimização — {}\n\n\
         - **LLM Geral:** `{llm_usada}`\n\
         - **Tokens consumidos:** {tokens_gastos}\n\
         - **Arquivos alterados:** {}\n\n\
         ## Resumo\n{resumo_llm}\n\n\
         ## Repetições detectadas\n{}\n",
        proj.nome,
        if arquivos_alterados.is_empty() {
            "nenhum arquivo modificado diretamente".into()
        } else {
            arquivos_alterados.join(", ")
        },
        diag.padroes
            .iter()
            .map(|p| format!("- [{}] `{}` ({}x)", p.origem, p.assinatura, p.ocorrencias))
            .collect::<Vec<_>>()
            .join("\n")
    );

    let _ = registrar_pagina_wiki(
        state,
        &escopo,
        &format!("decisions/relatorio-kernel-{ts}.md"),
        &format!("Relatório Kernel: {}", proj.nome),
        "decision",
        &detalhes_md,
        std::slice::from_ref(&proj.nome),
    )
    .await;

    let titulos_aprs: Vec<String> = aprendizados_saida
        .iter()
        .map(|a| a.titulo.clone())
        .collect();
    let mut relatorio_id = None;
    let msg_chat = format!(
        "Relatório do Núcleo Autônomo (.lua) para '{}': {}",
        proj.nome, resumo_llm
    );

    let _ = est
        .mudar(|e| {
            if let Some(p) = e.projetos.iter_mut().find(|p| p.id == proj.id) {
                if p.memoria.trim().is_empty() {
                    p.memoria = escopo.clone();
                }
                p.ultima_otimizacao_em = ts;
            }
            let rid = e.novo_id("rel");
            e.kernel_relatorios.insert(
                0,
                RelatorioKernel {
                    id: rid.clone(),
                    tipo: "otimizacao".into(),
                    projeto_id: proj.id.clone(),
                    projeto_nome: proj.nome.clone(),
                    escopo: escopo.clone(),
                    titulo: format!("Otimização autônoma: {}", proj.nome),
                    resumo: resumo_llm.clone(),
                    detalhes_md: detalhes_md.clone(),
                    arquivos_alterados: arquivos_alterados.clone(),
                    aprendizados: titulos_aprs.clone(),
                    llm_utilizada: llm_usada.clone(),
                    tokens_gastos,
                    em: ts,
                },
            );
            e.kernel_relatorios.truncate(80);
            let mid = e.novo_id("m");
            e.mensagens.push(Mensagem {
                id: mid,
                projeto: proj.id.clone(),
                canal: "geral".into(),
                autor: "sistema".into(),
                texto: msg_chat.clone(),
                em: ts,
                estado: "ok".into(),
            });
            e.podar_mensagens(&proj.id);
            relatorio_id = Some(rid);
            Ok(())
        })
        .await;

    Ok(ResultadoOtimizacao {
        ok: true,
        projeto_id: proj.id,
        projeto_nome: proj.nome,
        arquivos_alterados,
        resumo: resumo_llm,
        relatorio_id,
        aprendizados: aprendizados_saida,
        tokens_gastos,
    })
}

/// Serializa resumo enxuto de todos os contextos/projetos para o script `.lua`.
pub(crate) async fn montar_snapshot_contextos(
    state: &WebState,
    projeto_id: Option<&str>,
) -> serde_json::Value {
    let est = estacao(state);
    let e = est.estado.lock().await;
    let mut projetos = Vec::new();
    let mut chats = Vec::new();

    for p in e
        .projetos
        .iter()
        .filter(|p| projeto_id.is_none_or(|id| p.id == id))
    {
        let msgs = e.mensagens.iter().filter(|m| m.projeto == p.id).count();
        let item = serde_json::json!({
            "id": p.id,
            "nome": p.nome,
            "pasta": p.pasta,
            "memoria": p.memoria,
            "eh_chat": eh_conversa(p),
            "ativo": p.nucleo.ativo,
            "aguardando": !p.nucleo.aguardando_confirmacao.is_empty(),
            "objetivo_inicial": p.objetivo_inicial,
            "llm_ativa": p.nucleo.llm_ativa.as_ref().map(|m| m.chave.clone()).unwrap_or_default(),
            "mensagens": msgs,
            "agentes": p.agentes.len(),
            "unificado_de": p.unificado_de,
        });
        if eh_conversa(p) {
            chats.push(item);
        } else {
            projetos.push(item);
        }
    }

    serde_json::json!({
        "projetos": projetos,
        "chats": chats,
        "total_relatorios": e.kernel_relatorios.iter().filter(|r| projeto_id.is_none_or(|id| r.projeto_id == id)).count(),
        "total_trocas_llm": projeto_id.and_then(|id| e.projeto(id)).map_or(e.llm_trocas.len(), |p| p.llm_trocas.len()),
    })
}

/// Responde interativamente ao usuário no chat de um projeto usando o Núcleo `.lua` + LLM do projeto,
/// executando ações autônomas diretamente na pasta do projeto quando aplicável.
pub(crate) async fn responder_no_projeto(
    state: Arc<WebState>,
    est: Arc<super::estado::Estacao>,
    projeto_id: String,
    canal: String,
    msg_id: String,
    texto_usuario: String,
    tarefa: Option<String>,
) {
    let (proj_opt, historico, contexto_global) = {
        let e = est.estado.lock().await;
        let p = e.projeto(&projeto_id).cloned();
        let msgs: Vec<String> = e
            .mensagens
            .iter()
            .rev()
            .filter(|m| m.projeto == projeto_id && m.id != msg_id && !m.texto.trim().is_empty())
            .take(12)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .map(|m| {
                let quem = match m.autor.as_str() {
                    "voce" => "Usuário",
                    "nucleo" | "sistema" => "Núcleo",
                    other => other,
                };
                format!(
                    "[{quem}]: {}",
                    m.texto.chars().take(600).collect::<String>()
                )
            })
            .collect();
        (p, msgs, e.contexto_global.clone())
    };

    let Some(proj) = proj_opt else {
        let _ = est
            .mudar(|e| {
                if let Some(m) = e.mensagem_mut(&msg_id) {
                    m.estado = "erro".into();
                    m.texto = "Projeto não encontrado.".into();
                }
                Ok(())
            })
            .await;
        return;
    };

    let tarefa = tarefa.or_else(|| proj.nucleo.tarefa_aguardando.clone());
    let diag = detectar_repeticoes_projeto(&state, &projeto_id).await;
    let candidatos = diag
        .as_ref()
        .map(|d| d.arquivos_candidatos.clone())
        .unwrap_or_default();
    let (pasta_expandida, contexto_codigo) = coletar_contexto_pasta(&proj.pasta, &candidatos);
    let resumo_diag = diag
        .as_ref()
        .map(|d| format!("{} (score={})", d.resumo, d.score))
        .unwrap_or_default();

    let objetivo = if proj.objetivo_inicial.trim().is_empty() {
        texto_usuario.clone()
    } else {
        proj.objetivo_inicial.clone()
    };

    let pendencia = if proj.nucleo.aguardando_confirmacao.trim().is_empty() {
        String::new()
    } else {
        format!(
            "\nConfirmação anterior pendente: {}\n",
            proj.nucleo.aguardando_confirmacao
        )
    };

    let prompt = format!(
        "Você é a LLM Núcleo autônoma embutida do projeto '{}'. Não existem subagentes neste projeto: \
         você analisa o projeto, conversa diretamente com o usuário e executa as soluções por conta própria.\n\
         Diretriz / primeira mensagem do projeto: {}\n\
         Contexto global: {}\n\
         Contexto do projeto: {}\n{}\
         Diagnóstico atual do projeto: {}\n\
         Trechos da pasta do projeto:\n{}\n\
         Histórico recente do chat:\n{}\n\
         Nova mensagem do usuário: {}\n\n\
         Regras:\n\
         - Se já puder resolver ou melhorar algo concreto com segurança, faça agora via `acoes`.\n\
         - Se precisar confirmar uma escolha importante ou ambígua antes de mudar algo grande, pergunte de forma breve e objetiva em `confirmacao` e explique em `resposta`.\n\
         - Responda preferencialmente em JSON válido no formato:\n\
         {{\"resposta\":\"Sua resposta clara em pt-BR ao usuário\",\"confirmacao\":\"\",\"acoes\":[{{\"arquivo\":\"caminho/relativo\",\"buscar\":\"trecho exato\",\"substituir\":\"novo trecho\",\"criar\":\"\",\"motivo\":\"por quê\"}}],\"aprendizados\":[{{\"categoria\":\"concepts\",\"titulo\":\"Aprendizado\",\"conteudo\":\"Resumo\"}}]}}",
        proj.nome,
        objetivo,
        contexto_global.chars().take(600).collect::<String>(),
        proj.contexto.chars().take(800).collect::<String>(),
        pendencia,
        resumo_diag,
        contexto_codigo,
        historico.join("\n"),
        texto_usuario
    );

    let mut gasto_ciclo = 0u64;
    let chamada = chamar_llm_geral(
        &state,
        Some(&projeto_id),
        &prompt,
        &proj.pasta,
        UsoNucleo::Conversa(&msg_id),
        &mut gasto_ciclo,
    );
    let parada = || {
        super::processo::paradas()
            .lock()
            .is_ok_and(|mut p| p.remove(&msg_id))
    };
    let aguardar_parada = async {
        while !parada() {
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        }
    };
    let resposta = tokio::select! {
        biased;
        () = aguardar_parada => Err("Parado pelo operador.".into()),
        res = chamada => res,
    };
    if est.estado.lock().await.projeto(&projeto_id).is_none() {
        return;
    }
    match resposta {
        Ok(resp) => {
            let mut texto_final = resp.texto.trim().to_owned();
            let mut confirmacao_nova = String::new();
            let mut arquivos_alterados = Vec::new();
            let mut aprendizados = Vec::new();

            if let Some(json) = extrair_json_bruto(&resp.texto)
                && let Ok(plano) = serde_json::from_value::<PlanoOtimizacaoLlm>(json)
            {
                if !plano.resposta.trim().is_empty() {
                    texto_final = plano.resposta.trim().to_owned();
                } else if !plano.resumo.trim().is_empty() {
                    texto_final = plano.resumo.trim().to_owned();
                }
                confirmacao_nova = plano.confirmacao.trim().to_owned();
                if confirmacao_nova.is_empty()
                    && let Some(raiz) = &pasta_expandida
                {
                    arquivos_alterados = aplicar_edicoes_confinadas(raiz, &plano.acoes);
                }
                aprendizados = plano.aprendizados;
            }

            if !confirmacao_nova.is_empty() && !texto_final.contains(&confirmacao_nova) {
                texto_final.push_str(&format!("\n\n**Confirmação:** {confirmacao_nova}"));
            }
            if !arquivos_alterados.is_empty() {
                texto_final.push_str(&format!(
                    "\n\n**Arquivos atualizados diretamente pelo Núcleo:** `{}`",
                    arquivos_alterados.join("`, `")
                ));
            }
            if texto_final.is_empty() {
                texto_final = "Análise concluída pelo Núcleo do projeto.".into();
            }

            let escopo = if proj.memoria.trim().is_empty() {
                format!("default/{}", slugificar(&proj.nome))
            } else {
                proj.memoria.clone()
            };
            let mut titulos_aprs = Vec::new();
            for ap in &aprendizados {
                let cat = match ap.categoria.trim() {
                    "decisions" | "gotchas" | "_rules" | "concepts" => ap.categoria.trim(),
                    _ => "concepts",
                };
                titulos_aprs.push(ap.titulo.clone());
                let _ = registrar_pagina_wiki(
                    &state,
                    &escopo,
                    &format!("{cat}/{}.md", slugificar(&ap.titulo)),
                    &ap.titulo,
                    cat.trim_end_matches('s'),
                    &ap.conteudo,
                    std::slice::from_ref(&proj.nome),
                )
                .await;
            }

            let ts = agora();
            let _ = est
                .mudar(|e| {
                    if let Some(m) = e.mensagem_mut(&msg_id) {
                        m.estado = if confirmacao_nova.is_empty() {
                            "ok"
                        } else {
                            "aguardando_confirmacao"
                        }
                        .into();
                        m.canal = canal.clone();
                        m.texto = texto_final.clone();
                        m.em = ts;
                    }
                    if !arquivos_alterados.is_empty() {
                        let rid = e.novo_id("rel");
                        e.kernel_relatorios.insert(
                            0,
                            RelatorioKernel {
                                id: rid,
                                tipo: "otimizacao".into(),
                                projeto_id: projeto_id.clone(),
                                projeto_nome: proj.nome.clone(),
                                escopo: escopo.clone(),
                                titulo: format!("Ação autônoma em {}", proj.nome),
                                resumo: texto_final.chars().take(280).collect(),
                                detalhes_md: texto_final.clone(),
                                arquivos_alterados: arquivos_alterados.clone(),
                                aprendizados: titulos_aprs,
                                llm_utilizada: resp.chave_modelo.clone(),
                                tokens_gastos: resp.tokens,
                                em: ts,
                            },
                        );
                        e.kernel_relatorios.truncate(80);
                    }
                    if let Some(t) = e
                        .tarefas
                        .iter_mut()
                        .find(|t| Some(&t.id) == tarefa.as_ref() && t.projeto == projeto_id)
                    {
                        t.status = if confirmacao_nova.is_empty() {
                            "concluida"
                        } else {
                            "aguardando_confirmacao"
                        }
                        .into();
                        t.progresso = if confirmacao_nova.is_empty() {
                            "Concluída pelo núcleo."
                        } else {
                            "Aguardando confirmação no chat."
                        }
                        .into();
                        t.resultado.clone_from(&texto_final);
                        t.atualizado = ts;
                    }
                    if let Some(p) = e.projetos.iter_mut().find(|p| p.id == projeto_id) {
                        p.nucleo.tarefa_aguardando = if confirmacao_nova.is_empty() {
                            None
                        } else {
                            tarefa
                        };
                        if !arquivos_alterados.is_empty() {
                            p.ultima_otimizacao_em = ts;
                        }
                        p.nucleo.aguardando_confirmacao = confirmacao_nova;
                        p.nucleo.ultimo_resumo = texto_final.chars().take(180).collect();
                    }
                    Ok(())
                })
                .await;
        }
        Err(err) => {
            let _ = est
                .mudar(|e| {
                    if let Some(m) = e.mensagem_mut(&msg_id) {
                        m.estado = "erro".into();
                        m.texto = format!("Núcleo do projeto indisponível: {err}");
                        m.em = agora();
                    }
                    if let Some(t) = e
                        .tarefas
                        .iter_mut()
                        .find(|t| Some(&t.id) == tarefa.as_ref() && t.status == "executando")
                    {
                        t.status = "erro".into();
                        t.progresso = "Falha no núcleo do projeto.".into();
                        t.resultado = err;
                        t.atualizado = agora();
                    }
                    Ok(())
                })
                .await;
        }
    }
}
