-- Núcleo autônomo em Lua 5.4 da Estação I.A.
-- Este kernel define a arquitetura de decisão autônoma sem depender de
-- delegação manual do operador:
--   1) Avalia e calibra a LLM Geral mais capaz (auto-substituindo quando outra
--      LLM autenticada entrega melhor desempenho na mesclagem/orquestração).
--   2) Identifica chats/projetos fragmentados sobre o mesmo assunto
--      (ex.: múltiplas conversas sobre "transporte aipf") e unifica
--      fisicamente em um único projeto canônico + contexto wiki consolidado.
--   3) Vasculha o uso contínuo de cada projeto em busca de repetições e
--      gargalos, aplica otimizações diretamente nos arquivos do projeto e
--      registra aprendizados estruturados + relatório final.

local function log(msg)
  estacao.registrar_log(tostring(msg))
end

local function resumo_vazio()
  return {
    ok = true,
    llm_ativa = "",
    substituicoes = {},
    unificacoes = {},
    otimizacoes = {},
    relatorios = {},
    logs = {},
  }
end

function kernel_ciclo(opcoes)
  opcoes = opcoes or {}
  local saida = resumo_vazio()
  local alvo_id = (opcoes.projeto_id and opcoes.projeto_id ~= "") and opcoes.projeto_id or nil

  -- 1. Seleção e auto-substituição da LLM Geral (do projeto alvo ou global) dentro do orçamento.
  local calibracao = estacao.calibrar_llm_geral(opcoes.calibrar == true, alvo_id or "")
  saida.llm_ativa = calibracao.llm_ativa or ""
  if calibracao.trocada and calibracao.troca then
    table.insert(saida.substituicoes, calibracao.troca)
    log("Auto-substituição da LLM: " .. tostring(calibracao.troca.anterior) .. " -> " .. tostring(calibracao.troca.nova))
  else
    log("LLM ativa: " .. tostring(saida.llm_ativa))
  end

  if calibracao.orcamento_esgotado then
    log("Orçamento de tokens atingido; ciclo limitado às verificações determinísticas.")
  end

  -- 2. No ciclo global, unifica chats/projetos fragmentados sobre o mesmo assunto.
  if not alvo_id then
    local planos = estacao.planejar_unificacao()
    if type(planos) == "table" then
      for _, plano in ipairs(planos) do
        local origem_qtd = (type(plano.origens) == "table") and #plano.origens or 0
        if origem_qtd >= 2 then
          local res = estacao.unificar_projetos(plano)
          if res and res.ok then
            table.insert(saida.unificacoes, res)
            if res.relatorio_id then
              table.insert(saida.relatorios, res.relatorio_id)
            end
            log("Projeto unificado: " .. tostring(res.nome_canonico) .. " (" .. tostring(origem_qtd) .. " contextos)")
          end
        end
      end
    end
  end

  -- 3. Cada projeto tem seu núcleo próprio: calibra sua LLM e age de forma autônoma
  --    seguindo a diretriz inicial + repetições/oportunidades detectadas no projeto.
  local contextos = estacao.listar_contextos()
  local projetos = (type(contextos) == "table" and type(contextos.projetos) == "table") and contextos.projetos or {}

  local limite_otim = tonumber(opcoes.max_otimizacoes) or (alvo_id and 1 or 4)
  local executadas = 0

  for _, proj in ipairs(projetos) do
    local alvo_valido = (not alvo_id) or (proj.id == alvo_id)
    if alvo_valido and (alvo_id or proj.ativo) and not proj.aguardando and (not proj.eh_chat) and executadas < limite_otim then
      if not alvo_id then
        local cal_proj = estacao.calibrar_llm_geral(opcoes.calibrar == true, proj.id)
        if cal_proj and cal_proj.trocada and cal_proj.troca then
          table.insert(saida.substituicoes, cal_proj.troca)
          log("Auto-substituição em '" .. tostring(proj.nome) .. "': " .. tostring(cal_proj.troca.anterior) .. " -> " .. tostring(cal_proj.troca.nova))
        end
      end

      local diag = estacao.detectar_repeticoes(proj.id)
      local tem_objetivo = (type(proj.objetivo_inicial) == "string") and (proj.objetivo_inicial ~= "")
      if diag and ((tonumber(diag.score) or 0) >= 2 or (opcoes.forcar_otimizacao == true) or (alvo_id and tem_objetivo)) then
        log("Núcleo de '" .. tostring(proj.nome) .. "' agindo (score=" .. tostring(diag.score) .. ").")
        local otim = estacao.otimizar_projeto(proj.id, diag)
        if otim and otim.ok then
          executadas = executadas + 1
          table.insert(saida.otimizacoes, otim)
          if otim.relatorio_id then
            table.insert(saida.relatorios, otim.relatorio_id)
          end
          if type(otim.aprendizados) == "table" then
            for _, apr in ipairs(otim.aprendizados) do
              estacao.registrar_aprendizado(
                proj.memoria or "",
                apr.categoria or "concepts",
                apr.titulo or ("Aprendizado " .. tostring(proj.nome)),
                apr.conteudo or "",
                { tostring(proj.nome) }
              )
            end
          end
        end
      end
    end
  end

  saida.logs = estacao.obter_logs()
  return saida
end
