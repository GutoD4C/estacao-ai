//! Diagnóstico contínuo de uso, detecção de repetições, otimização autônoma e entrega de relatórios.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::estado::{Estado, Mensagem, Projeto, RelatorioKernel, agora, eh_conversa, estacao};
use super::llm_geral::{chamar_llm_geral, extrair_json_bruto};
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

fn aplicar_edicoes_confinadas(raiz: &Path, edicoes: &[EdicaoArquivo]) -> Vec<String> {
    let mut alterados = Vec::new();
    for ed in edicoes {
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
        if projeto_ocupado_manual(&e, projeto_id) {
            return Err("Projeto em execução manual no momento; otimização adiada.".into());
        }
        p.clone()
    };

    let pasta_expandida = if proj.pasta.trim().is_empty() {
        None
    } else {
        let p = expandir_home(proj.pasta.trim());
        p.is_dir().then_some(p)
    };

    // Coleta trechos dos arquivos candidatos para contextualizar a LLM Geral sem estourar prompt.
    let mut contexto_codigo = String::new();
    if let Some(raiz) = &pasta_expandida {
        for rel in diag.arquivos_candidatos.iter().take(4) {
            if let Some(abs) = resolver_arquivo_confinado(raiz, rel)
                && let Ok(txt) = std::fs::read_to_string(&abs)
            {
                let trecho: String = txt.chars().take(2800).collect();
                contexto_codigo.push_str(&format!("\n--- Arquivo: {rel} ---\n{trecho}\n"));
            }
        }
    }

    let prompt = format!(
        "Você é a LLM Geral do núcleo autônomo do Estação I.A atuando no projeto '{}'.\n\
         Diagnóstico de repetições encontrado:\n{}\n{}\n\
         Proponha otimizações concretas. Quando houver código-fonte anexado, forneça edições exatas \
         de string (buscar -> substituir) para eliminar repetições e melhorar clareza.\n\
         Responda SOMENTE JSON válido no formato:\n\
         {{\"resumo\":\"O que foi otimizado\",\"acoes\":[{{\"arquivo\":\"caminho/relativo\",\"buscar\":\"trecho exato\",\"substituir\":\"trecho otimizado\",\"motivo\":\"por quê\"}}],\"aprendizados\":[{{\"categoria\":\"concepts\",\"titulo\":\"Título curto\",\"conteudo\":\"Lição aprendida ligada ao projeto\"}}]}}",
        proj.nome,
        serde_json::to_string_pretty(&diag.padroes).unwrap_or_default(),
        contexto_codigo
    );

    let mut tokens_gastos = 0u64;
    let mut arquivos_alterados = Vec::new();
    let mut resumo_llm = String::new();
    let mut aprendizados_saida: Vec<AprendizadoExtraido> = Vec::new();
    let mut llm_usada = String::from("kernel-deterministico");

    if let Ok(resp) = chamar_llm_geral(state, &prompt, &proj.pasta, true, false, gasto_ciclo).await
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
pub(crate) async fn montar_snapshot_contextos(state: &WebState) -> serde_json::Value {
    let est = estacao(state);
    let e = est.estado.lock().await;
    let mut projetos = Vec::new();
    let mut chats = Vec::new();

    for p in &e.projetos {
        let msgs = e.mensagens.iter().filter(|m| m.projeto == p.id).count();
        let item = serde_json::json!({
            "id": p.id,
            "nome": p.nome,
            "pasta": p.pasta,
            "memoria": p.memoria,
            "eh_chat": eh_conversa(p),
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
        "total_relatorios": e.kernel_relatorios.len(),
        "total_trocas_llm": e.llm_trocas.len(),
    })
}
