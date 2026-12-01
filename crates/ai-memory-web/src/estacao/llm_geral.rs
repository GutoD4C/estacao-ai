//! Seleção, orçamento, avaliação contínua e auto-substituição da LLM Geral e por projeto.
//!
//! Cada projeto mantém sua própria LLM núcleo autônoma (`Projeto.nucleo`) e o
//! kernel global (`Estado.kernel_config`) coordena a unificação entre projetos.
//! Ambos compartilham os mesmos provedores API e CLIs autenticadas, avaliam
//! qualidade/latência/erros, respeitam o teto de orçamento e realizam
//! auto-substituição quando outro candidato entrega resultado superior.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use ai_memory_llm::{ChatRequest, LlmProvider};
use serde::Serialize;

use super::catalogo::provedores_catalogo;
use super::estado::{
    Agente, Estado, KernelConfig, MetricaModeloLlm, ModeloLlmGeral, TrocaLlmGeral, agora, estacao,
};
use super::processo::executar_comando;
use crate::state::WebState;

#[derive(Clone, Serialize)]
pub(crate) struct CandidatoLlm {
    pub modelo: ModeloLlmGeral,
    pub capacidade_base: f32,
    pub score_composto: f32,
    pub metricas: MetricaModeloLlm,
    pub ativo: bool,
}

#[derive(Clone, Serialize)]
pub(crate) struct ResultadoCalibracao {
    pub llm_ativa: String,
    pub trocada: bool,
    pub orcamento_esgotado: bool,
    pub troca: Option<TrocaLlmGeral>,
    pub candidatos: Vec<CandidatoLlm>,
}

pub(crate) struct RespostaLlmGeral {
    pub texto: String,
    pub chave_modelo: String,
    pub tokens: u64,
}

fn hoje_iso() -> String {
    let ts = jiff::Timestamp::now();
    ts.strftime("%Y-%m-%d").to_string()
}

pub(crate) fn alvo_ref<'a>(
    estado: &'a Estado,
    projeto_id: Option<&str>,
) -> (&'a KernelConfig, &'a HashMap<String, MetricaModeloLlm>) {
    if let Some(pid) = projeto_id.filter(|s| !s.trim().is_empty())
        && let Some(p) = estado.projeto(pid)
    {
        return (&p.nucleo, &p.llm_metricas);
    }
    (&estado.kernel_config, &estado.llm_metricas)
}

pub(crate) fn alvo_mut<'a>(
    estado: &'a mut Estado,
    projeto_id: Option<&str>,
) -> (
    &'a mut KernelConfig,
    &'a mut HashMap<String, MetricaModeloLlm>,
    &'a mut Vec<TrocaLlmGeral>,
) {
    if let Some(pid) = projeto_id.filter(|s| !s.trim().is_empty())
        && let Some(idx) = estado.projetos.iter().position(|p| p.id == pid)
    {
        let p = &mut estado.projetos[idx];
        return (&mut p.nucleo, &mut p.llm_metricas, &mut p.llm_trocas);
    }
    (
        &mut estado.kernel_config,
        &mut estado.llm_metricas,
        &mut estado.llm_trocas,
    )
}

/// Garante que o contador diário de tokens reinicie quando mudar o dia UTC.
pub(crate) fn normalizar_dia_orcamento(cfg: &mut KernelConfig) {
    let hoje = hoje_iso();
    if cfg.dia_tokens != hoje {
        cfg.dia_tokens = hoje;
        cfg.tokens_hoje = 0;
    }
}

/// Retorna quanto ainda pode ser gasto no dia e no ciclo atual.
pub(crate) fn saldo_orcamento(cfg: &KernelConfig, gasto_ciclo: u64) -> (bool, u64) {
    let dia_rest = cfg.orcamento_tokens_dia.saturating_sub(cfg.tokens_hoje);
    let ciclo_rest = cfg.orcamento_tokens_ciclo.saturating_sub(gasto_ciclo);
    let disponivel = dia_rest.min(ciclo_rest);
    (disponivel == 0, disponivel)
}

/// Pontuação base de capacidade de raciocínio e síntese arquitetural (0.0..=1.0).
pub(crate) fn pontuacao_capacidade(fornecedor: &str, modelo: &str, origem: &str) -> f32 {
    let m = modelo.to_ascii_lowercase();
    let f = fornecedor.to_ascii_lowercase();
    let mut base: f32 = if m.contains("opus") {
        0.97
    } else if m.contains("gpt-6") || m.contains("gpt-5") || m.contains("o3") {
        0.95
    } else if m.contains("gemini-3") || m.contains("gemini-2.5-pro") {
        0.93
    } else if m.contains("sonnet") || m.contains("codex") {
        0.90
    } else if m.contains("pro") || m.contains("large") || m.contains("max") {
        0.86
    } else if m.contains("flash") || m.contains("haiku") || m.contains("mini") || m.contains("low")
    {
        0.72
    } else {
        0.80
    };

    if f.contains("anthropic") || f.contains("claude") {
        base += 0.015;
    } else if f.contains("openai") || f.contains("codex") {
        base += 0.01;
    }
    if origem == "api" {
        base += 0.01;
    }
    base.clamp(0.1, 1.0)
}

/// Score composto de escolha da LLM, ponderando desempenho real em mesclagem/execução.
/// Modelos ainda não testados recebem fator conservador (`0.88`) para não
/// desbancarem modelos já validados sem antes comprovarem qualidade em benchmark.
pub(crate) fn calcular_score_composto(capacidade: f32, m: &MetricaModeloLlm) -> f32 {
    let total = m.chamadas_ok + m.chamadas_erro;
    if total == 0 {
        return (capacidade * 0.88).clamp(0.1, 0.88);
    }
    let taxa_ok = m.chamadas_ok as f32 / total as f32;
    let qualidade = if m.qualidade_media > 0.0 {
        m.qualidade_media
    } else {
        capacidade
    };
    let mesclagem = if m.nota_mesclagem > 0.0 {
        m.nota_mesclagem
    } else {
        qualidade
    };
    let bonus_lat = if m.latencia_media_ms == 0 {
        0.8
    } else {
        (1.0 - (m.latencia_media_ms as f32 / 30_000.0)).clamp(0.1, 1.0)
    };
    (0.50 * mesclagem + 0.25 * taxa_ok + 0.15 * capacidade + 0.10 * bonus_lat).clamp(0.0, 1.0)
}

fn adicionar_provider_api(
    out: &mut Vec<(ModeloLlmGeral, Arc<dyn LlmProvider>)>,
    chaves: &mut HashSet<String>,
    provider: &Arc<dyn LlmProvider>,
) {
    let fornecedor = provider.name().trim().to_owned();
    let modelo = provider.model().trim().to_owned();
    if fornecedor.is_empty() || modelo.is_empty() {
        return;
    }
    let chave = format!("api:{fornecedor}:{modelo}");
    if !chaves.insert(chave.clone()) {
        return;
    }
    out.push((
        ModeloLlmGeral {
            chave,
            origem: "api".into(),
            rotulo: format!("{fornecedor} · {modelo} (API)"),
            fornecedor,
            modelo,
            comando: String::new(),
        },
        Arc::clone(provider),
    ));
}

pub(crate) fn coletar_providers_api(
    state: &WebState,
) -> Vec<(ModeloLlmGeral, Arc<dyn LlmProvider>)> {
    let mut out = Vec::new();
    let mut chaves = HashSet::new();
    let Some(providers) = state.llm_providers() else {
        return out;
    };
    if let Some(default) = &providers.default {
        adicionar_provider_api(&mut out, &mut chaves, default);
    }
    for p in providers.overrides.values() {
        adicionar_provider_api(&mut out, &mut chaves, p);
    }
    out
}

/// Descobre todos os modelos autenticados (API configurada + CLIs locais logadas).
pub(crate) async fn listar_candidatos_llm(
    state: &WebState,
    estado: &Estado,
    projeto_id: Option<&str>,
    incluir_catalogo_cli: bool,
) -> Vec<CandidatoLlm> {
    let mut modelos: Vec<ModeloLlmGeral> = coletar_providers_api(state)
        .into_iter()
        .map(|(m, _)| m)
        .collect();
    let mut chaves: HashSet<String> = modelos.iter().map(|m| m.chave.clone()).collect();

    if incluir_catalogo_cli {
        for p in provedores_catalogo().await {
            if !p.instalado
                || p.login == Some(false)
                || estado
                    .ferramentas_desativadas
                    .iter()
                    .any(|f| f == p.fornecedor)
            {
                continue;
            }
            // A CLI produz o plano. Somente o núcleo deve efetivar suas edições.
            let comando = match p.fornecedor {
                "claude" => {
                    r#"claude -p --tools "" --strict-mcp-config --model {modelo} --output-format json"#
                }
                "codex" => {
                    "codex exec --ephemeral --ignore-user-config --sandbox read-only --skip-git-repo-check -m {modelo} -"
                }
                "antigravity-cli" => {
                    r#"agy --mode plan --sandbox --disable-slash-commands --model {modelo} --output-format json -p "$(cat)""#
                }
                "opencode" => r#"opencode run --agent plan -m {modelo} "$(cat)""#,
                "gemini" => r#"gemini --approval-mode plan -m {modelo} -p "$(cat)""#,
                "pi" => r#"pi -p --no-tools --no-extensions --model {modelo} "$(cat)""#,
                "ollama" => p.comando,
                _ => continue,
            };
            for opt in &p.modelos {
                let chave = format!("cli:{}:{}", p.fornecedor, opt.id);
                if chaves.insert(chave.clone()) {
                    modelos.push(ModeloLlmGeral {
                        chave,
                        origem: "cli".into(),
                        fornecedor: p.fornecedor.to_owned(),
                        modelo: opt.id.clone(),
                        rotulo: format!("{} · {}", p.rotulo, opt.nome),
                        comando: comando.to_owned(),
                    });
                }
            }
        }
    }

    let (cfg, metricas_alvo) = alvo_ref(estado, projeto_id);
    let ativa_chave = cfg
        .llm_ativa
        .as_ref()
        .map(|m| m.chave.as_str())
        .unwrap_or("");

    let mut candidatos: Vec<CandidatoLlm> = modelos
        .into_iter()
        .map(|m| {
            let cap = pontuacao_capacidade(&m.fornecedor, &m.modelo, &m.origem);
            let met = metricas_alvo.get(&m.chave).cloned().unwrap_or_default();
            let score = calcular_score_composto(cap, &met);
            let ativo = m.chave == ativa_chave;
            CandidatoLlm {
                modelo: m,
                capacidade_base: cap,
                score_composto: score,
                metricas: met,
                ativo,
            }
        })
        .collect();

    candidatos.sort_by(|a, b| {
        b.score_composto
            .total_cmp(&a.score_composto)
            .then_with(|| b.capacidade_base.total_cmp(&a.capacidade_base))
            .then_with(|| a.modelo.chave.cmp(&b.modelo.chave))
    });
    candidatos
}

/// Garante uma LLM selecionada (global ou do projeto) e realiza auto-substituição se houver melhor candidata.
pub(crate) fn selecionar_ou_substituir_melhor(
    estado: &mut Estado,
    projeto_id: Option<&str>,
    candidatos: &[CandidatoLlm],
    motivo_preferido: Option<&str>,
) -> Option<TrocaLlmGeral> {
    let melhor = candidatos.first()?;
    let id_troca = estado.novo_id("tr");
    let (cfg, _metricas, trocas) = alvo_mut(estado, projeto_id);
    let atual = cfg.llm_ativa.clone();
    match atual {
        None => {
            cfg.llm_ativa = Some(melhor.modelo.clone());
            None
        }
        Some(ant) if ant.chave == melhor.modelo.chave => None,
        Some(ant) => {
            let ant_cand = candidatos.iter().find(|c| c.modelo.chave == ant.chave);
            let score_ant = ant_cand.map(|c| c.score_composto).unwrap_or(0.0);
            let ant_disponivel = ant_cand.is_some();

            let precisa_trocar = !ant_disponivel
                || melhor.score_composto >= score_ant + 0.04
                || ant_cand.is_some_and(|c| {
                    c.metricas.chamadas_erro > c.metricas.chamadas_ok
                        && c.metricas.chamadas_erro >= 1
                });

            if !precisa_trocar {
                return None;
            }

            let motivo = motivo_preferido.map(str::to_owned).unwrap_or_else(|| {
                if !ant_disponivel {
                    format!(
                        "Modelo anterior '{}' indisponível; promovendo '{}' ({:.2}).",
                        ant.chave, melhor.modelo.chave, melhor.score_composto
                    )
                } else {
                    format!(
                        "'{}' ({:.2}) superou '{}' ({:.2}) em desempenho/mesclagem.",
                        melhor.modelo.chave, melhor.score_composto, ant.chave, score_ant
                    )
                }
            });

            let troca = TrocaLlmGeral {
                id: id_troca,
                em: agora(),
                anterior: ant.chave,
                nova: melhor.modelo.chave.clone(),
                motivo,
                score_anterior: score_ant,
                score_nova: melhor.score_composto,
            };
            cfg.llm_ativa = Some(melhor.modelo.clone());
            trocas.insert(0, troca.clone());
            trocas.truncate(50);
            Some(troca)
        }
    }
}

/// Avalia objetivamente a qualidade de uma resposta JSON ou textual (0.0..=1.0).
pub(crate) fn avaliar_qualidade_resposta(texto: &str, espera_json: bool) -> f32 {
    let limpa = texto.trim();
    if limpa.is_empty() {
        return 0.0;
    }
    if espera_json {
        if let Some(val) = extrair_json_bruto(limpa) {
            let riqueza = match &val {
                serde_json::Value::Object(map) => (map.len() as f32 / 3.0).clamp(0.4, 1.0),
                serde_json::Value::Array(arr) => {
                    if arr.is_empty() {
                        0.75
                    } else {
                        0.95
                    }
                }
                _ => 0.4,
            };
            return (0.55 + 0.45 * riqueza).clamp(0.0, 1.0);
        }
        return 0.25;
    }
    let palavras = limpa.split_whitespace().count();
    let score_len = (palavras as f32 / 80.0).clamp(0.25, 1.0);
    (0.45 + 0.55 * score_len).clamp(0.0, 1.0)
}

/// Extrai o primeiro bloco JSON válido mesmo quando cercado por markdown.
pub(crate) fn extrair_json_bruto(texto: &str) -> Option<serde_json::Value> {
    if let Ok(v) = serde_json::from_str::<serde_json::Value>(texto.trim()) {
        return Some(v);
    }
    let sem_cerca = texto
        .trim()
        .strip_prefix("```json")
        .or_else(|| texto.trim().strip_prefix("```"))
        .and_then(|s| s.strip_suffix("```"))
        .map(str::trim);
    if let Some(inner) = sem_cerca
        && let Ok(v) = serde_json::from_str::<serde_json::Value>(inner)
    {
        return Some(v);
    }
    let inicio = texto.find(['{', '['])?;
    let fim = texto.rfind(['}', ']'])?;
    if fim < inicio {
        return None;
    }
    serde_json::from_str::<serde_json::Value>(&texto[inicio..=fim]).ok()
}

/// Amostra de desempenho coletada em uma chamada de modelo.
pub(crate) struct AmostraDesempenho {
    pub ok: bool,
    pub latencia_ms: u64,
    pub qualidade: f32,
    pub nota_mesclagem: Option<f32>,
    pub tokens: u64,
}

pub(crate) fn registrar_desempenho_modelo(
    estado: &mut Estado,
    projeto_id: Option<&str>,
    chave: &str,
    amostra: AmostraDesempenho,
) {
    let (cfg, metricas, _) = alvo_mut(estado, projeto_id);
    normalizar_dia_orcamento(cfg);
    cfg.tokens_hoje = cfg.tokens_hoje.saturating_add(amostra.tokens);

    let m = metricas.entry(chave.to_owned()).or_default();
    if amostra.ok {
        m.chamadas_ok += 1;
        let n = m.chamadas_ok;
        m.latencia_media_ms = ((m.latencia_media_ms * (n - 1)) + amostra.latencia_ms) / n;
        m.qualidade_media =
            ((m.qualidade_media * (n - 1) as f32) + amostra.qualidade.clamp(0.0, 1.0)) / n as f32;
        if let Some(nm) = amostra.nota_mesclagem {
            let prev = if m.nota_mesclagem > 0.0 {
                m.nota_mesclagem
            } else {
                nm
            };
            m.nota_mesclagem = ((prev * (n - 1) as f32) + nm.clamp(0.0, 1.0)) / n as f32;
        }
    } else {
        m.chamadas_erro += 1;
        m.qualidade_media = (m.qualidade_media * 0.7).clamp(0.0, 1.0);
        if amostra.nota_mesclagem.is_some() {
            m.nota_mesclagem = (m.nota_mesclagem * 0.7).clamp(0.0, 1.0);
        }
    }
    m.tokens_totais = m.tokens_totais.saturating_add(amostra.tokens);
    m.ultima_avaliacao_em = agora();
}

async fn executar_modelo_bruto(
    state: &WebState,
    modelo: &ModeloLlmGeral,
    prompt: &str,
    pasta_trabalho: &str,
    max_tokens: u32,
    registro: Option<(&str, &str)>,
) -> Result<(String, u64, u64), String> {
    let inicio = Instant::now();
    if modelo.origem == "api" {
        let providers = coletar_providers_api(state);
        let Some((_, provider)) = providers.into_iter().find(|(m, _)| m.chave == modelo.chave)
        else {
            return Err(format!("Provider API '{}' não encontrado", modelo.chave));
        };
        let req = ChatRequest::user_prompt(prompt).with_max_tokens(max_tokens);
        let resp = provider
            .complete(req)
            .await
            .map_err(|e| format!("Falha API ({}): {e}", modelo.chave))?;
        let tokens = resp
            .usage
            .map(|u| u64::from(u.input_tokens) + u64::from(u.output_tokens))
            .unwrap_or_else(|| ((prompt.len() + resp.text.len()) / 4).max(1) as u64);
        let ms = inicio.elapsed().as_millis() as u64;
        return Ok((resp.text, tokens, ms));
    }

    let agente = Agente {
        id: "nucleo".into(),
        nome: "LLM Geral".into(),
        fornecedor: modelo.fornecedor.clone(),
        modelo: modelo.modelo.clone(),
        comando: modelo.comando.clone(),
        papel: "arquiteto".into(),
        ..Default::default()
    };
    let saida = executar_comando(
        &agente,
        pasta_trabalho,
        prompt,
        registro,
        Some(Duration::from_secs(180)),
    )
    .await?;
    let tokens = saida
        .uso
        .map(|(i, o)| i + o)
        .unwrap_or_else(|| ((prompt.len() + saida.texto.len()) / 4).max(1) as u64);
    let ms = inicio.elapsed().as_millis() as u64;
    Ok((saida.texto, tokens, ms))
}

/// Calibra os modelos disponíveis (global ou do projeto) e realiza auto-substituição quando necessário.
pub(crate) async fn calibrar_e_auto_substituir(
    state: &WebState,
    projeto_id: Option<&str>,
    forcar_benchmark: bool,
    gasto_ciclo: &mut u64,
) -> ResultadoCalibracao {
    let est = estacao(state);
    let mut estado_snap = {
        let mut g = est.estado.lock().await;
        normalizar_dia_orcamento(alvo_mut(&mut g, projeto_id).0);
        g.clone()
    };

    let candidatos_ini = listar_candidatos_llm(state, &estado_snap, projeto_id, true).await;
    let (esgotado, saldo) = saldo_orcamento(alvo_ref(&estado_snap, projeto_id).0, *gasto_ciclo);

    if forcar_benchmark && !esgotado && saldo >= 512 && candidatos_ini.len() >= 2 {
        let prompt_bench = "Responda APENAS JSON válido no formato {\"nome_canonico\":\"Transporte AIPF\",\"resumo\":\"Consolidação de rotas e fretes\",\"confianca\":0.95} unificando: ['Chat frete AIPF', 'Transporte AIPF rotas', 'Projeto transporte AIPF'].";
        let apis: Vec<&CandidatoLlm> = candidatos_ini
            .iter()
            .filter(|c| c.modelo.origem == "api")
            .collect();
        let alvo_bench: Vec<&CandidatoLlm> = if apis.len() >= 2 {
            apis.into_iter().take(3).collect()
        } else {
            candidatos_ini.iter().take(2).collect()
        };
        let mut resultados: Vec<(String, f32, u64, u64, bool)> = Vec::new();
        for cand in alvo_bench {
            match executar_modelo_bruto(state, &cand.modelo, prompt_bench, "", 256, None).await {
                Ok((txt, tok, ms)) => {
                    *gasto_ciclo = gasto_ciclo.saturating_add(tok);
                    let q = avaliar_qualidade_resposta(&txt, true);
                    resultados.push((cand.modelo.chave.clone(), q, ms, tok, true));
                }
                Err(_) => {
                    resultados.push((cand.modelo.chave.clone(), 0.0, 30_000, 0, false));
                }
            }
        }
        let _ = est
            .mudar(|e| {
                if projeto_id.is_some_and(|id| e.projeto(id).is_none()) {
                    return Err("Projeto inexistente.".into());
                }
                for (chave, q, ms, tok, ok) in &resultados {
                    registrar_desempenho_modelo(
                        e,
                        projeto_id,
                        chave,
                        AmostraDesempenho {
                            ok: *ok,
                            latencia_ms: *ms,
                            qualidade: *q,
                            nota_mesclagem: Some(*q),
                            tokens: *tok,
                        },
                    );
                }
                Ok(())
            })
            .await;
        estado_snap = est.estado.lock().await.clone();
    }

    let candidatos_fin = listar_candidatos_llm(state, &estado_snap, projeto_id, true).await;
    let troca = est
        .mudar(|e| {
            if projeto_id.is_some_and(|id| e.projeto(id).is_none()) {
                return Err("Projeto inexistente.".into());
            }
            normalizar_dia_orcamento(alvo_mut(e, projeto_id).0);
            Ok(selecionar_ou_substituir_melhor(
                e,
                projeto_id,
                &candidatos_fin,
                None,
            ))
        })
        .await
        .ok()
        .flatten();

    let estado_final = est.estado.lock().await.clone();
    let candidatos_finais = listar_candidatos_llm(state, &estado_final, projeto_id, true).await;
    let llm_ativa = alvo_ref(&estado_final, projeto_id)
        .0
        .llm_ativa
        .as_ref()
        .map(|m| m.chave.clone())
        .unwrap_or_default();

    ResultadoCalibracao {
        llm_ativa,
        trocada: troca.is_some(),
        orcamento_esgotado: esgotado,
        troca,
        candidatos: candidatos_finais,
    }
}

/// Executa a LLM ativa (global ou do projeto) com fallback e auto-substituição automática.
pub(crate) enum UsoNucleo<'a> {
    Conversa(&'a str),
    Otimizacao,
    Unificacao,
}

pub(crate) async fn chamar_llm_geral(
    state: &WebState,
    projeto_id: Option<&str>,
    prompt: &str,
    pasta_trabalho: &str,
    uso: UsoNucleo<'_>,
    gasto_ciclo: &mut u64,
) -> Result<RespostaLlmGeral, String> {
    let registro = match uso {
        UsoNucleo::Conversa(msg) => projeto_id.map(|p| (msg, p)),
        _ => None,
    };
    let espera_json = !matches!(uso, UsoNucleo::Conversa(_));
    let nota_como_mesclagem = matches!(uso, UsoNucleo::Unificacao);
    let est = estacao(state);
    let snapshot = {
        let mut g = est.estado.lock().await;
        if projeto_id.is_some_and(|id| g.projeto(id).is_none()) {
            return Err("Projeto inexistente.".into());
        }
        normalizar_dia_orcamento(alvo_mut(&mut g, projeto_id).0);
        g.clone()
    };

    let cfg_ref = alvo_ref(&snapshot, projeto_id).0;
    let (esgotado, saldo) = saldo_orcamento(cfg_ref, *gasto_ciclo);
    if esgotado || saldo < 128 {
        return Err("Orçamento de tokens do núcleo autônomo atingido.".into());
    }

    let candidatos = listar_candidatos_llm(state, &snapshot, projeto_id, true).await;
    if candidatos.is_empty() {
        return Err("Nenhuma LLM autenticada encontrada no servidor ou nas CLIs locais.".into());
    }

    let mut fila: Vec<ModeloLlmGeral> = Vec::with_capacity(candidatos.len());
    if let Some(ativa) = &cfg_ref.llm_ativa
        && let Some(c) = candidatos.iter().find(|c| c.modelo.chave == ativa.chave)
    {
        fila.push(c.modelo.clone());
    }
    for c in &candidatos {
        if !fila.iter().any(|m| m.chave == c.modelo.chave) {
            fila.push(c.modelo.clone());
        }
    }

    let mut primeiro_chave = fila.first().map(|m| m.chave.clone()).unwrap_or_default();
    let max_tok = saldo.min(4096) as u32;
    let mut ultimo_erro = String::new();

    for (idx, modelo) in fila.iter().take(3).enumerate() {
        match executar_modelo_bruto(state, modelo, prompt, pasta_trabalho, max_tok, registro).await
        {
            Ok((texto, tokens, latencia_ms)) => {
                *gasto_ciclo = gasto_ciclo.saturating_add(tokens);
                let q = avaliar_qualidade_resposta(&texto, espera_json);
                let nm = nota_como_mesclagem.then_some(q);
                let _ = est
                    .mudar(|e| {
                        if projeto_id.is_some_and(|id| e.projeto(id).is_none()) { return Err("Projeto inexistente.".into()); }
                        registrar_desempenho_modelo(
                            e,
                            projeto_id,
                            &modelo.chave,
                            AmostraDesempenho {
                                ok: q >= 0.45,
                                latencia_ms,
                                qualidade: q,
                                nota_mesclagem: nm,
                                tokens,
                            },
                        );
                        if idx > 0 && q >= 0.55 {
                            let motivo = format!(
                                "Auto-substituição após falha/baixa entrega de '{}'; '{}' entregou qualidade {:.2}.",
                                primeiro_chave, modelo.chave, q
                            );
                            let id_tr = e.novo_id("tr");
                            let (cfg, met_map, trocas) = alvo_mut(e, projeto_id);
                            let anterior_score = met_map
                                .get(&primeiro_chave)
                                .map(|m| calcular_score_composto(0.8, m))
                                .unwrap_or(0.0);
                            let nova_score = met_map
                                .get(&modelo.chave)
                                .map(|m| calcular_score_composto(0.8, m))
                                .unwrap_or(q);
                            let tr = TrocaLlmGeral {
                                id: id_tr,
                                em: agora(),
                                anterior: primeiro_chave.clone(),
                                nova: modelo.chave.clone(),
                                motivo,
                                score_anterior: anterior_score,
                                score_nova: nova_score,
                            };
                            cfg.llm_ativa = Some(modelo.clone());
                            trocas.insert(0, tr);
                            trocas.truncate(50);
                        } else {
                            let met_snap = alvo_ref(e, projeto_id).1.clone();
                            let mut cands = candidatos.clone();
                            for c in &mut cands {
                                if let Some(m) = met_snap.get(&c.modelo.chave) {
                                    c.metricas = m.clone();
                                    c.score_composto =
                                        calcular_score_composto(c.capacidade_base, m);
                                }
                            }
                            cands.sort_by(|a, b| b.score_composto.total_cmp(&a.score_composto));
                            let _ = selecionar_ou_substituir_melhor(e, projeto_id, &cands, None);
                        }
                        Ok(())
                    })
                    .await;

                if q < 0.45 && idx + 1 < fila.len().min(3) {
                    primeiro_chave = modelo.chave.clone();
                    ultimo_erro = format!("Resposta insuficiente ({q:.2}) de {}", modelo.chave);
                    continue;
                }

                return Ok(RespostaLlmGeral {
                    texto,
                    chave_modelo: modelo.chave.clone(),
                    tokens,
                });
            }
            Err(err) => {
                let _ = est
                    .mudar(|e| {
                        if projeto_id.is_some_and(|id| e.projeto(id).is_none()) {
                            return Err("Projeto inexistente.".into());
                        }
                        registrar_desempenho_modelo(
                            e,
                            projeto_id,
                            &modelo.chave,
                            AmostraDesempenho {
                                ok: false,
                                latencia_ms: 30_000,
                                qualidade: 0.0,
                                nota_mesclagem: nota_como_mesclagem.then_some(0.0),
                                tokens: 0,
                            },
                        );
                        Ok(())
                    })
                    .await;
                ultimo_erro = err;
            }
        }
    }

    Err(if ultimo_erro.is_empty() {
        "Nenhuma LLM conseguiu responder.".into()
    } else {
        ultimo_erro
    })
}
