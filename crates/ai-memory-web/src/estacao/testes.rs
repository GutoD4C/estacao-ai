use std::collections::HashSet;

#[test]
fn modelo_001_le_estado_anterior_sem_perder_projetos_e_mensagens() {
    let antigo = serde_json::json!({
        "projetos": [{"id": "p1", "nome": "Projeto existente"}],
        "mensagens": [{"id": "m1", "projeto": "p1", "texto": "Histórico existente",
            "canal": "geral", "autor": "voce", "em": 1, "estado": "ok"}],
        "contexto_global": "Contexto existente", "seq": 42
    });
    let estado: super::estado::Estado = serde_json::from_value(antigo).unwrap();
    assert_eq!(estado.projetos[0].nome, "Projeto existente");
    assert_eq!(estado.mensagens[0].texto, "Histórico existente");
    assert_eq!(estado.contexto_global, "Contexto existente");
    assert_eq!(estado.seq, 42);
    assert!(!estado.nostr_perfil.autenticado);
}
use std::sync::Arc;
#[cfg(unix)]
use std::time::Duration;

use super::catalogo::{OpcaoModelo, Provedor, aplicar_auto_configuracao, modelos_por_tab};
use super::consumo::{janela_json, modelo_bate};
use super::estado::{
    Agente, Estacao, Estado, MAX_MENSAGENS_POR_PROJETO, Mensagem, NostrPerfil, PAPEIS, Projeto,
    Tarefa, agente_online_no_projeto, grupo_do_agente, limite_agentes_por_pessoa, papel,
};
use super::execucao::{
    Debate, agendar, destinos_chat_geral, detectar_pedido_debate, extrair_delegacoes,
    pedido_debate, proximos, registrar_avaliacoes_mediador,
};
use super::http::Acao;
use super::memoria::{MemoriaPrompt, PaginaMemoria, montar_prompt};
use super::processo::{
    Saida, dividir_tokens_comando, interpretar_saida, limpar_texto_cli, resolver_comando,
};
#[cfg(unix)]
use super::processo::{
    TEMPO_MAXIMO, cli_encontrada, em_andamento, executar_comando, paradas, parar_execucoes,
};
use super::terminal::rodar_terminal;
use super::youtube::extrair_resultados_youtube;

#[test]
fn abrir_libera_execucoes_e_preserva_estado_ilegivel() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("estacao");
    std::fs::create_dir_all(&dir).unwrap();
    let mut e = Estado::default();
    e.tarefas.push(Tarefa {
        status: "executando".into(),
        ..Tarefa::default()
    });
    e.mensagens.push(Mensagem {
        estado: "pensando".into(),
        ..Mensagem::default()
    });
    std::fs::write(dir.join("estado.json"), serde_json::to_vec(&e).unwrap()).unwrap();
    let est = Estacao::abrir(tmp.path());
    let e = est.estado.try_lock().unwrap();
    assert_eq!(e.tarefas[0].status, "erro");
    assert_eq!(e.mensagens[0].estado, "erro");
    drop(e);

    std::fs::write(dir.join("estado.json"), b"{quebrado").unwrap();
    let est = Estacao::abrir(tmp.path());
    assert!(est.estado.try_lock().unwrap().tarefas.is_empty());
    let copias = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|f| {
            f.as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with("estado.json.ilegivel-")
        })
        .count();
    assert_eq!(
        copias, 1,
        "o arquivo ilegível deve ser guardado, não perdido"
    );
}

#[tokio::test]
async fn gravar_atomico_sem_sobra_tmp_e_com_permissoes_restritas() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("estacao");
    let est = Estacao::abrir(tmp.path());

    est.mudar(|e| {
        e.contexto_global = "estado inicial".into();
        e.seq = 7;
        Ok(())
    })
    .await
    .unwrap();

    let arquivo = dir.join("estado.json");
    let lido: Estado = serde_json::from_slice(&std::fs::read(&arquivo).unwrap()).unwrap();
    assert_eq!(lido.contexto_global, "estado inicial");
    assert_eq!(lido.seq, 7);

    let sobras_tmp = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp")
        })
        .count();
    assert_eq!(
        sobras_tmp, 0,
        "não deve sobrar arquivo temporário após gravar"
    );

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let dir_mode = std::fs::metadata(&dir).unwrap().permissions().mode() & 0o777;
        let file_mode = std::fs::metadata(&arquivo).unwrap().permissions().mode() & 0o777;
        assert_eq!(
            dir_mode, 0o700,
            "diretório estacao deve ter permissão 0o700"
        );
        assert_eq!(file_mode, 0o600, "estado.json deve ter permissão 0o600");
    }

    // Nova gravação substitui atomicamente mantendo permissões e sem sobras `.tmp`.
    est.mudar(|e| {
        e.contexto_global = "estado atualizado".into();
        Ok(())
    })
    .await
    .unwrap();
    let atualizado: Estado = serde_json::from_slice(&std::fs::read(&arquivo).unwrap()).unwrap();
    assert_eq!(atualizado.contexto_global, "estado atualizado");
    let sobras_tmp_apos = std::fs::read_dir(&dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp")
        })
        .count();
    assert_eq!(sobras_tmp_apos, 0);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt as _;
        let file_mode = std::fs::metadata(&arquivo).unwrap().permissions().mode() & 0o777;
        assert_eq!(file_mode, 0o600);
    }

    // Se o rename falhar (destino ocupado por diretório), o temporário deve ser limpo e a memória preservada.
    let falha_tmp = tempfile::tempdir().unwrap();
    let falha_dir = falha_tmp.path().join("estacao");
    std::fs::create_dir_all(falha_dir.join("estado.json")).unwrap();
    let est_falha = Estacao::abrir(falha_tmp.path());
    let err = est_falha
        .mudar(|e| {
            e.contexto_global = "nao deve persistir".into();
            Ok(())
        })
        .await;
    assert!(err.is_err());
    assert!(est_falha.estado.lock().await.contexto_global.is_empty());
    let sobras_falha = std::fs::read_dir(&falha_dir)
        .unwrap()
        .filter(|entry| {
            entry
                .as_ref()
                .unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".tmp")
        })
        .count();
    assert_eq!(
        sobras_falha, 0,
        "arquivo temporário deve ser removido quando rename falha"
    );
}

#[test]
fn abrir_estado_corrompido_cria_backup_ilegivel_com_conteudo_original() {
    let tmp = tempfile::tempdir().unwrap();
    let dir = tmp.path().join("estacao");
    std::fs::create_dir_all(&dir).unwrap();
    let corrompido = b"{json-corrompido-sem-fechamento";
    std::fs::write(dir.join("estado.json"), corrompido).unwrap();

    let est = Estacao::abrir(tmp.path());
    let estado = est.estado.try_lock().unwrap();
    assert!(estado.projetos.is_empty());
    assert_eq!(estado.seq, 0);
    assert!(!dir.join("estado.json").exists());

    let backups: Vec<_> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|entry| {
            let entry = entry.unwrap();
            let nome = entry.file_name().to_string_lossy().into_owned();
            nome.starts_with("estado.json.ilegivel-")
                .then_some(entry.path())
        })
        .collect();
    assert_eq!(backups.len(), 1);
    assert_eq!(std::fs::read(&backups[0]).unwrap(), corrompido);
}

fn ag(id: &str, nome: &str, funcao: &str) -> Agente {
    Agente {
        id: id.into(),
        nome: nome.into(),
        funcao: funcao.into(),
        comando: "cat".into(),
        ..Agente::default()
    }
}

#[test]
fn papeis_tem_ids_unicos_e_grupos_validos() {
    let ids: HashSet<_> = PAPEIS.iter().map(|p| p.id).collect();
    assert_eq!(ids.len(), PAPEIS.len());
    assert!(
        PAPEIS
            .iter()
            .all(|p| p.grupo == "projetos" || p.grupo == "chat")
    );
    for id in [
        "pensador",
        "desenvolvedor",
        "testador",
        "qa_seguranca",
        "documentador",
        "publicador",
        "filosofo",
        "pessoa",
    ] {
        assert!(papel(id).is_some(), "faltou o papel {id}");
    }
}

#[test]
fn chat_geral_vai_ao_pensador_salvo_mencao() {
    let pz = ag("a1", "Pensador", "pensador");
    let dev = ag("a2", "Dev", "desenvolvedor");
    let qa = ag("a3", "QA", "qa_seguranca");
    let proj = Projeto::default();
    let com = vec![pz.clone(), dev.clone(), qa.clone()];
    let ids = |v: Vec<Agente>| v.into_iter().map(|a| a.id).collect::<Vec<_>>();
    // Em Projetos com Pensador, APENAS o Pensador responde no chat e delega tarefas aos demais.
    assert_eq!(
        ids(destinos_chat_geral(&proj, &com, "como estruturar o login?")),
        ["a1"]
    );
    assert_eq!(
        ids(destinos_chat_geral(&proj, &com, "@Dev corrige o botão")),
        ["a1"]
    );
    // Sem Pensador: todos (ou citados).
    let sem = vec![dev.clone(), qa.clone()];
    assert_eq!(ids(destinos_chat_geral(&proj, &sem, "oi")), ["a2", "a3"]);
    assert_eq!(ids(destinos_chat_geral(&proj, &sem, "@QA revisa")), ["a3"]);
    // Sessão da aba Chat (`eh_chat: true`): sem @menção vai para todos os modelos da conversa.
    let sessao_chat = Projeto {
        eh_chat: true,
        ..Projeto::default()
    };
    assert_eq!(
        ids(destinos_chat_geral(
            &sessao_chat,
            &com,
            "vamos conversar sobre arquitetura"
        )),
        ["a1", "a2", "a3"]
    );
    assert_eq!(
        ids(destinos_chat_geral(&sessao_chat, &com, "@Dev o que acha?")),
        ["a2"]
    );

    // Delegações extraídas da resposta do Pensador viram tarefas para a equipe.
    let dels = extrair_delegacoes(
        &com,
        "a1",
        "Vou dividir em duas frentes:\n- @Dev: Criar endpoint de login\n@QA: Validar segurança do token",
    );
    assert_eq!(dels.len(), 2);
    assert_eq!(dels[0].0.id, "a2");
    assert_eq!(dels[0].1, "Criar endpoint de login");
    assert_eq!(dels[1].0.id, "a3");
    assert_eq!(dels[1].1, "Validar segurança do token");
}

#[test]
fn cotas_por_pessoa_e_hibernacao() {
    let meu = "npub1meupessoal000000000000000000000000000000000000000000000";
    let amigo1 = "npub1amigo0001000000000000000000000000000000000000000000000";
    let amigo2 = "npub1amigo0002000000000000000000000000000000000000000000000";

    let pessoal = Projeto {
        id: "p1".into(),
        dono_npub: meu.into(),
        compartilhado: false,
        ..Projeto::default()
    };
    assert_eq!(limite_agentes_por_pessoa(&pessoal, meu), 10);

    let comp2 = Projeto {
        id: "p2".into(),
        dono_npub: meu.into(),
        compartilhado: true,
        membros_npub: vec![amigo1.into()],
        ..Projeto::default()
    };
    assert_eq!(limite_agentes_por_pessoa(&comp2, meu), 5);

    let comp3 = Projeto {
        id: "p3".into(),
        dono_npub: meu.into(),
        compartilhado: true,
        membros_npub: vec![amigo1.into(), amigo2.into()],
        ..Projeto::default()
    };
    assert_eq!(limite_agentes_por_pessoa(&comp3, meu), 3);

    // Hibernação: agente de dono offline fica inativo na sala compartilhada.
    let mut e = Estado {
        nostr_perfil: NostrPerfil {
            npub: meu.into(),
            autenticado: true,
            ..NostrPerfil::default()
        },
        ..Estado::default()
    };
    e.presenca_salas.insert("p2".into(), vec![meu.into()]);
    let meu_ag = Agente {
        dono_npub: meu.into(),
        ..ag("a1", "Meu Agente", "pensador")
    };
    let amigo_ag = Agente {
        dono_npub: amigo1.into(),
        ..ag("a2", "Agente Amigo", "desenvolvedor")
    };
    assert!(agente_online_no_projeto(&e, &comp2, &meu_ag));
    assert!(!agente_online_no_projeto(&e, &comp2, &amigo_ag));

    // Mesmo se a presença da sala tiver apenas o outro participante ou estiver vazia,
    // os agentes do operador local (com meu npub ou sem dono_npub) continuam prontos.
    let meu_sem_dono = ag("a3", "Local Sem Dono", "desenvolvedor");
    e.presenca_salas.insert("p2".into(), vec![amigo2.into()]);
    assert!(agente_online_no_projeto(&e, &comp2, &meu_ag));
    assert!(agente_online_no_projeto(&e, &comp2, &meu_sem_dono));
    assert!(!agente_online_no_projeto(&e, &comp2, &amigo_ag));

    e.presenca_salas.remove("p2");
    assert!(agente_online_no_projeto(&e, &comp2, &meu_ag));
    assert!(!agente_online_no_projeto(&e, &comp2, &amigo_ag));

    // Quando o amigo entra online na sala, o agente dele acorda!
    e.presenca_salas
        .insert("p2".into(), vec![meu.into(), amigo1.into()]);
    assert!(agente_online_no_projeto(&e, &comp2, &amigo_ag));
}

fn cenario() -> (Estado, Projeto, Arc<MemoriaPrompt>) {
    let mut e = Estado {
        agentes: vec![
            ag("a1", "Pensador", "pensador"),
            ag("a2", "Dev", "desenvolvedor"),
            ag("a3", "Cético", "cetico"),
            ag("a4", "Otimista", "otimista"),
        ],
        ..Estado::default()
    };
    let p = Projeto {
        id: "p1".into(),
        nome: "Site".into(),
        agentes: vec!["a1".into(), "a2".into(), "a3".into(), "a4".into()],
        ..Projeto::default()
    };
    e.projetos.push(p.clone());
    (e, p, Arc::new(MemoriaPrompt::default()))
}

#[test]
fn debate_alterna_participantes_e_termina() {
    let (mut e, p, mem) = cenario();
    let d = Debate {
        tema: "IA no trabalho".into(),
        ordem: vec!["a3".into(), "a4".into()],
        restantes: 2,
    };
    let cet = e.agente("a3").cloned().unwrap();
    let ex = agendar(
        &mut e,
        &p,
        "geral",
        cet,
        &mem,
        Some(pedido_debate(&d)),
        Some(d),
    );
    assert!(
        ex.prompt.contains("Como você age"),
        "papel de chat usa prompt leve"
    );
    assert!(!ex.prompt.contains("Quadro de tarefas"));
    let f1 = proximos(&mut e, &p, &ex);
    assert_eq!(f1[0].agente.id, "a4");
    let f2 = proximos(&mut e, &p, &f1[0]);
    assert_eq!(f2[0].agente.id, "a3");
    assert!(proximos(&mut e, &p, &f2[0]).is_empty());
}

#[cfg(unix)]
#[tokio::test]
async fn terminal_roda_comando_e_resolve_cd() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let base = dir.path().display().to_string();
    let r = rodar_terminal(&base, "echo oi; echo erro 1>&2; exit 3")
        .await
        .unwrap();
    assert_eq!(r.codigo, Some(3));
    assert!(r.saida.contains("oi") && r.saida.contains("erro"));
    let r = rodar_terminal(&base, "cd sub").await.unwrap();
    assert!(r.pasta.ends_with("sub"), "{r:?}");
    let r = rodar_terminal(&r.pasta, "pwd").await.unwrap();
    assert!(r.saida.trim().ends_with("sub"));
    let r = rodar_terminal(&base, "cd nao-existe").await.unwrap();
    assert_eq!(r.codigo, Some(1));
    assert_eq!(r.pasta, base);
    assert!(rodar_terminal(&base, "  ").await.is_err());
}

#[tokio::test]
async fn terminal_nao_intercepta_cd_composto() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("sub")).unwrap();
    let base = dir.path().display().to_string();
    let r = rodar_terminal(&base, "cd sub").await.unwrap();
    assert_eq!(r.codigo, Some(0));
    assert!(r.pasta.ends_with("sub"), "{r:?}");

    let cmd_composto = if cfg!(windows) {
        "cd sub; Write-Output ok-composto"
    } else {
        "cd sub && echo ok-composto"
    };
    let r = rodar_terminal(&base, cmd_composto).await.unwrap();
    assert_eq!(r.codigo, Some(0), "{r:?}");
    assert!(r.saida.contains("ok-composto"), "{r:?}");
}

#[cfg(unix)]
#[test]
fn cli_encontrada_resolve_path_e_caminho() {
    assert!(cli_encontrada("sh -c 'echo'"));
    assert!(!cli_encontrada("cli-que-nao-existe-xyz -p"));
    assert!(!cli_encontrada(""));
    assert!(cli_encontrada("/bin/sh"));
}

#[test]
fn dividir_tokens_e_debate_automatico_funcionam() {
    let tokens =
        dividir_tokens_comando(r#"agy --model gemini-4 --output-format json -p "$(cat)""#).unwrap();
    assert_eq!(
        tokens,
        [
            "agy",
            "--model",
            "gemini-4",
            "--output-format",
            "json",
            "-p",
            "$(cat)"
        ]
    );
    assert!(dividir_tokens_comando("echo a | grep a").is_none());

    assert_eq!(
        detectar_pedido_debate("debate: Rust vs Go para serviços")
            .unwrap()
            .0,
        "Rust vs Go para serviços"
    );
    assert!(detectar_pedido_debate("vamos debater sobre arquitetura").is_some());
    assert!(detectar_pedido_debate("como faço um commit?").is_none());
}

#[test]
fn auto_configurar_por_grupo_separa_projetos_e_chat() {
    let a_sem: Acao = serde_json::from_str(r#"{"tipo":"auto_configurar"}"#).unwrap();
    assert!(matches!(a_sem, Acao::AutoConfigurar { grupo: None, .. }));
    let a_proj: Acao =
        serde_json::from_str(r#"{"tipo":"auto_configurar","grupo":"projetos"}"#).unwrap();
    assert!(matches!(
        a_proj,
        Acao::AutoConfigurar { grupo: Some(ref g), .. } if g == "projetos"
    ));

    let instalados = vec![
        Provedor {
            fornecedor: "codex",
            rotulo: "Codex",
            cli: "codex",
            instalado: true,
            login: None,
            comando: "codex exec -",
            modelos: vec![
                OpcaoModelo {
                    id: "gpt-6.1-sol".into(),
                    nome: "GPT-6.1-Sol".into(),
                },
                OpcaoModelo {
                    id: "gpt-6-luna".into(),
                    nome: "GPT-6-Luna".into(),
                },
            ],
            consumo: "",
            dica: String::new(),
        },
        Provedor {
            fornecedor: "antigravity-cli",
            rotulo: "Antigravity",
            cli: "agy",
            instalado: true,
            login: None,
            comando: "agy -p",
            modelos: vec![OpcaoModelo {
                id: "gemini-4-argon-medium".into(),
                nome: "Gemini 4 Argon".into(),
            }],
            consumo: "",
            dica: String::new(),
        },
    ];

    // 1. AutoConfigurar apenas "projetos": não cria agentes de chat nem "Conversa Rápida".
    let mut est = Estado::default();
    let ret = aplicar_auto_configuracao(&mut est, &instalados, Some("projetos"), None);
    assert!(ret.is_none());
    assert!(est.projetos.is_empty());
    assert!(est.agentes.iter().all(|a| grupo_do_agente(a) == "projetos"));
    assert!(est.agentes.iter().any(|a| a.funcao == "desenvolvedor"));
    assert!(!est.agentes.iter().any(|a| a.funcao == "mediador"));

    // 2. AutoConfigurar "chat": cria papéis de chat e coloca apenas eles em "Conversa Rápida".
    let chat_id = aplicar_auto_configuracao(&mut est, &instalados, Some("chat"), None).unwrap();
    let codex_chat = est
        .agentes
        .iter()
        .find(|a| a.fornecedor == "codex" && grupo_do_agente(a) == "chat")
        .unwrap();
    assert_eq!(codex_chat.modelo, "gpt-6-luna");
    assert!(codex_chat.comando.contains("model_reasoning_effort=low"));
    assert!(
        est.agentes
            .iter()
            .filter(|a| a.fornecedor == "codex" && grupo_do_agente(a) == "projetos")
            .all(|a| a.modelo == "gpt-6.1-sol" && a.comando == "codex exec -")
    );
    assert!(est.agentes.iter().any(|a| a.funcao == "mediador"));
    let chat = est.projeto(&chat_id).unwrap();
    assert!(chat.eh_chat);
    assert!(!chat.agentes.is_empty());
    assert!(
        chat.agentes
            .iter()
            .all(|id| { est.agente(id).is_some_and(|a| grupo_do_agente(a) == "chat") })
    );
}

#[test]
fn pontuacao_mediador_e_youtube_parser_funcionam() {
    let mut e = Estado::default();
    e.agentes.push(ag("a1", "Cético", "cetico"));
    e.agentes.push(ag("a2", "Mediador", "mediador"));
    e.projetos.push(Projeto {
        id: "pr1".into(),
        nome: "Júri".into(),
        agentes: vec!["a1".into(), "a2".into()],
        eh_chat: true,
        ..Projeto::default()
    });
    let mut texto = "Boa síntese.\nAVALIACAO_JSON: [{\"agente\":\"Cético\",\"clareza\":9,\"fundamentacao\":8,\"colaboracao\":7,\"pontos_fortes\":\"Boas perguntas\",\"melhorar\":\"Citar exemplos práticos\"}]".to_owned();
    let n = registrar_avaliacoes_mediador(&mut e, "pr1", "m1", &mut texto, true);
    assert_eq!(n, 1);
    assert_eq!(e.avaliacoes.len(), 1);
    assert_eq!(e.avaliacoes[0].agente_id, "a1");
    assert!((e.avaliacoes[0].media - 8.0).abs() < 0.01);
    assert!(!texto.contains("AVALIACAO_JSON"));
    assert!(texto.contains("Pontuação Interna do Mediador"));

    let s = montar_prompt(
        &e,
        &e.projetos[0],
        &e.agentes[0],
        "geral",
        &MemoriaPrompt::default(),
        None,
        None,
    );
    assert!(s.contains("Citar exemplos práticos"));

    let html = r#"<html><script>var ytInitialData = {"contents":{"twoColumnSearchResultsRenderer":{"primaryContents":{"sectionListRenderer":{"contents":[{"itemSectionRenderer":{"contents":[{"videoRenderer":{"videoId":"jfKfPfyJRdk","title":{"runs":[{"text":"lofi hip hop radio"}]},"ownerText":{"runs":[{"text":"Lofi Girl"}]},"lengthText":{"simpleText":"AO VIVO"}}}]}}]}}}}};</script></html>"#;
    let vids = extrair_resultados_youtube(html);
    assert_eq!(vids.len(), 1);
    assert_eq!(vids[0].id, "jfKfPfyJRdk");
    assert_eq!(vids[0].title, "lofi hip hop radio");
}

#[test]
fn janela_aceita_numero_e_data() {
    let v = serde_json::json!({"used_percentage": 42.5, "resets_at": 1_800_000_000});
    assert_eq!(janela_json(Some(&v)), (Some(42.5), Some(1_800_000_000)));
    let v = serde_json::json!({"utilization": 10, "resets_at": "2026-11-16T10:00:00Z"});
    assert_eq!(janela_json(Some(&v)).0, Some(10.0));
    assert!(janela_json(Some(&v)).1.is_some());
}

#[test]
fn chat_geral_respeita_mencoes_e_poda() {
    let mut e = Estado::default();
    for i in 0..(MAX_MENSAGENS_POR_PROJETO + 3) {
        e.mensagens.push(Mensagem {
            id: i.to_string(),
            projeto: "p".into(),
            ..Mensagem::default()
        });
    }
    e.podar_mensagens("p");
    assert_eq!(e.mensagens.len(), MAX_MENSAGENS_POR_PROJETO);
    assert_eq!(e.mensagens[0].id, "3");
}

#[test]
fn prompt_traz_contextos_e_tarefa() {
    let mut e = Estado {
        contexto_global: "Responder em pt-BR".into(),
        ..Estado::default()
    };
    e.agentes.push(Agente {
        id: "ag1".into(),
        nome: "Claude".into(),
        comando: "cat".into(),
        ..Agente::default()
    });
    let p = Projeto {
        id: "pr1".into(),
        nome: "Site".into(),
        agentes: vec!["ag1".into()],
        memoria: "ws/site".into(),
        contexto: "Usa Rust".into(),
        ..Projeto::default()
    };
    let t = Tarefa {
        titulo: "Criar página".into(),
        ..Tarefa::default()
    };
    let mem = MemoriaPrompt {
        globais: vec![PaginaMemoria {
            path: "_rules/estilo.md".into(),
            title: "Regra global".into(),
            resumo: "Sem duplicar lógica.".into(),
            ..PaginaMemoria::default()
        }],
        projeto: vec![PaginaMemoria {
            path: "decisions/arquitetura.md".into(),
            title: "Arquitetura".into(),
            resumo: "Axum + Askama".into(),
            ..PaginaMemoria::default()
        }],
    };
    let s = montar_prompt(&e, &p, &e.agentes[0], "geral", &mem, Some(&t), None);
    for trecho in [
        "Responder em pt-BR",
        "Usa Rust",
        "workspace=\"ws\"",
        "Criar página",
        "Sem duplicar lógica.",
        "Axum + Askama",
    ] {
        assert!(s.contains(trecho), "faltou {trecho}");
    }
}

#[test]
fn resolver_comando_lida_com_modelo_vazio_e_preenchido() {
    assert_eq!(
        resolver_comando("claude -p --model {modelo}", ""),
        "claude -p"
    );
    assert_eq!(
        resolver_comando("codex exec --skip-git-repo-check -m {modelo} -", "  "),
        "codex exec --skip-git-repo-check -"
    );
    assert_eq!(
        resolver_comando("claude -p --model {modelo}", "claude-sonnet-4-5"),
        "claude -p --model claude-sonnet-4-5"
    );
}

#[test]
fn modelo_bate_compara_apelidos_e_ids() {
    assert!(modelo_bate("opus", "claude-opus-5-5"));
    assert!(modelo_bate("claude-opus-5-5", "claude-opus-5-5"));
    assert!(!modelo_bate("sonnet", "claude-opus-5-5"));
    assert!(!modelo_bate("sonnet", ""));
    assert!(modelo_bate("", "qualquer"));
}

#[cfg(unix)]
#[tokio::test]
async fn comando_recebe_prompt_e_reporta_erro() {
    let a = Agente {
        comando: "cat".into(),
        ..Agente::default()
    };
    assert_eq!(
        executar_comando(&a, "", "olá", None, Some(TEMPO_MAXIMO))
            .await
            .unwrap()
            .texto,
        "olá"
    );
    let a = Agente {
        comando: "echo falhou >&2; exit 3".into(),
        ..Agente::default()
    };
    assert!(
        executar_comando(&a, "", "", None, Some(TEMPO_MAXIMO))
            .await
            .unwrap_err()
            .contains("falhou")
    );
}

#[test]
fn agy_models_vira_lista() {
    let t = "Fetching available models...\ngemini-4-argon-medium\tGemini 4 Argon (Medium)\nclaude-opus-5-5-low\tClaude Opus 5.5 (Low)\n";
    let m = modelos_por_tab(t);
    assert_eq!(m.len(), 2);
    assert_eq!(m[0].id, "gemini-4-argon-medium");
    assert_eq!(m[1].nome, "Claude Opus 5.5 (Low)");
}

#[test]
fn saida_json_das_clis_vira_texto_e_tokens() {
    let claude = r#"{"type":"result","is_error":false,"result":"Oi!","usage":{"input_tokens":10,"cache_creation_input_tokens":5,"output_tokens":3}}"#;
    assert_eq!(
        interpretar_saida(claude),
        Saida {
            texto: "Oi!".into(),
            uso: Some((15, 3))
        }
    );
    let agy = r#"{"status":"SUCCESS","response":"OK\n","usage":{"input_tokens":12038,"output_tokens":32,"thinking_tokens":27}}"#;
    assert_eq!(
        interpretar_saida(agy),
        Saida {
            texto: "OK".into(),
            uso: Some((12038, 59))
        }
    );
    assert_eq!(interpretar_saida("texto simples").texto, "texto simples");
    assert_eq!(interpretar_saida(r#"{"x":1}"#).uso, None);
}

#[cfg(unix)]
#[tokio::test]
async fn parar_mata_o_grupo_inteiro_incluindo_o_neto() {
    let tmp = tempfile::tempdir().unwrap();
    let pidf = tmp.path().join("neto.pid");
    let a = Agente {
        id: "ag-parar".into(),
        comando: format!("sleep 30 & echo $! > '{}'; wait", pidf.display()),
        ..Agente::default()
    };
    let exec = tokio::spawn(async move {
        executar_comando(&a, "", "", Some(("m-parar", "pr-parar")), None).await
    });
    let mut neto = 0u32;
    for _ in 0..100 {
        if let Some(p) = std::fs::read_to_string(&pidf)
            .ok()
            .and_then(|t| t.trim().parse().ok())
        {
            neto = p;
            break;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    assert!(neto > 0, "o neto não iniciou");
    assert_eq!(
        parar_execucoes(|proj, ag| proj == "pr-parar" && ag == "ag-parar"),
        1
    );
    let fim = tokio::time::timeout(Duration::from_secs(5), exec).await;
    assert!(fim.is_ok(), "a execução não terminou depois de parar");
    tokio::time::sleep(Duration::from_millis(200)).await;
    let vivo = std::process::Command::new("kill")
        .args(["-0", &neto.to_string()])
        .status()
        .is_ok_and(|s| s.success())
        && !std::fs::read_to_string(format!("/proc/{neto}/stat"))
            .ok()
            .and_then(|s| s.rsplit_once(") ").map(|(_, rest)| rest.starts_with('Z')))
            .unwrap_or(false);
    assert!(!vivo, "o processo neto continuou rodando");
    assert!(em_andamento().lock().unwrap().get("m-parar").is_none());
    paradas().lock().unwrap().remove("m-parar");
}

#[test]
fn limpar_texto_cli_remove_ansi_e_preserva_acentuacao() {
    let bruta = "\x1b[1;32mOlá!\x1b[0m\r\nSou o **Pensador** — ação & revisão.\r\n\x1b]0;titulo\x07Linha 1\rLinha final";
    let limpa = limpar_texto_cli(bruta);
    assert_eq!(
        limpa,
        "Olá!\nSou o **Pensador** — ação & revisão.\nLinha final"
    );
}

#[test]
fn limpar_referencias_orfas_remove_avaliacoes_e_presenca_de_projetos_excluidos() {
    let mut e = Estado::default();
    e.projetos.push(Projeto {
        id: "pr-ativo".into(),
        nome: "Ativo".into(),
        ..Projeto::default()
    });
    e.avaliacoes.push(super::estado::AvaliacaoAgente {
        id: "av1".into(),
        projeto: "pr-ativo".into(),
        mensagem_id: "m1".into(),
        agente_id: "ag1".into(),
        agente_nome: "Cético".into(),
        nota_clareza: 8,
        nota_fundamentacao: 8,
        nota_colaboracao: 8,
        media: 8.0,
        pontos_fortes: String::new(),
        melhorar: String::new(),
        em: 1,
    });
    e.avaliacoes.push(super::estado::AvaliacaoAgente {
        id: "av-orfa".into(),
        projeto: "pr-removido".into(),
        mensagem_id: "m2".into(),
        agente_id: "ag1".into(),
        agente_nome: "Cético".into(),
        nota_clareza: 7,
        nota_fundamentacao: 7,
        nota_colaboracao: 7,
        media: 7.0,
        pontos_fortes: String::new(),
        melhorar: String::new(),
        em: 2,
    });
    e.presenca_salas
        .insert("pr-ativo".into(), vec!["npub1ativo".into()]);
    e.presenca_salas
        .insert("pr-removido".into(), vec!["npub1orfao".into()]);

    e.limpar_referencias_orfas();

    assert_eq!(e.avaliacoes.len(), 1);
    assert_eq!(e.avaliacoes[0].id, "av1");
    assert_eq!(e.presenca_salas.len(), 1);
    assert!(e.presenca_salas.contains_key("pr-ativo"));
    assert!(!e.presenca_salas.contains_key("pr-removido"));
}

#[test]
fn mediador_aguarda_todos_falantes_e_pontua_todos() {
    let a1 = ag("a1", "Filósofo", "filosofo");
    let a2 = ag("a2", "Cético", "cetico");
    let a3 = ag("a3", "Pragmático", "pragmatico");
    let med = ag("a4", "Mediador", "mediador");
    let sala = Projeto {
        id: "ch1".into(),
        nome: "Roda de ideias".into(),
        agentes: vec!["a1".into(), "a2".into(), "a3".into(), "a4".into()],
        eh_chat: true,
        ..Projeto::default()
    };
    let equipe = vec![a1.clone(), a2.clone(), a3.clone(), med.clone()];

    // 1. Sem @Mediador, os 3 falantes respondem primeiro; o Mediador aguarda.
    let dest = destinos_chat_geral(&sala, &equipe, "Como melhorar o projeto?");
    let dest_ids: Vec<_> = dest.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(dest_ids, ["a1", "a2", "a3"]);

    let mut e = Estado {
        agentes: equipe,
        projetos: vec![sala.clone()],
        mensagens: vec![
            Mensagem {
                id: "m0".into(),
                projeto: "ch1".into(),
                canal: "geral".into(),
                autor: "voce".into(),
                texto: "Como melhorar o projeto?".into(),
                em: 1,
                estado: "ok".into(),
            },
            Mensagem {
                id: "m1".into(),
                projeto: "ch1".into(),
                canal: "geral".into(),
                autor: "a1".into(),
                texto: "Pensando no propósito central.".into(),
                em: 2,
                estado: "ok".into(),
            },
            Mensagem {
                id: "m2".into(),
                projeto: "ch1".into(),
                canal: "geral".into(),
                autor: "a2".into(),
                texto: String::new(),
                em: 3,
                estado: "pensando".into(),
            },
            Mensagem {
                id: "m3".into(),
                projeto: "ch1".into(),
                canal: "geral".into(),
                autor: "a3".into(),
                texto: String::new(),
                em: 4,
                estado: "pensando".into(),
            },
        ],
        seq: 100,
        ..Estado::default()
    };

    let mem = Arc::new(MemoriaPrompt::default());
    let ex1 = agendar(&mut e, &sala, "geral", a1.clone(), &mem, None, None);
    // Ainda há outros falantes "pensando": Mediador NÃO deve ser disparado prematuramente.
    let p1 = proximos(&mut e, &sala, &ex1);
    assert!(
        p1.is_empty(),
        "Mediador não deve disparar antes dos outros terminarem"
    );

    // Todos os 3 falantes concluem suas respostas.
    e.mensagens.retain(|m| m.id != ex1.mensagem);
    for m in &mut e.mensagens {
        if m.id == "m2" {
            m.texto = "Precisamos checar os riscos.".into();
            m.estado = "ok".into();
        } else if m.id == "m3" {
            m.texto = "Vamos priorizar entregas curtas.".into();
            m.estado = "ok".into();
        }
    }
    let mut ex3 = agendar(&mut e, &sala, "geral", a3.clone(), &mem, None, None);
    e.mensagens.retain(|m| m.id != ex3.mensagem);
    ex3.mensagem = "m3".into();

    let p3 = proximos(&mut e, &sala, &ex3);
    assert_eq!(
        p3.len(),
        1,
        "Mediador deve disparar quando o último falante termina"
    );
    assert_eq!(p3[0].agente.id, "a4");
    assert!(p3[0].prompt.contains("Filósofo"));
    assert!(p3[0].prompt.contains("Cético"));
    assert!(p3[0].prompt.contains("Pragmático"));

    // Mesmo se o modelo retornar JSON só para 1 dos 3, todos os 3 recebem nota!
    let mut resp_parcial = "Boa discussão!\nAVALIACAO_JSON: [{\"agente\":\"Filósofo\",\"clareza\":9,\"fundamentacao\":8,\"colaboracao\":9,\"pontos_fortes\":\"Claro\",\"melhorar\":\"Dar exemplo\"}]".to_owned();
    let qtd =
        registrar_avaliacoes_mediador(&mut e, "ch1", &p3[0].mensagem, &mut resp_parcial, true);
    assert_eq!(qtd, 3);
    assert_eq!(e.avaliacoes.len(), 3);
    let nomes_avaliados: HashSet<_> = e
        .avaliacoes
        .iter()
        .map(|a| a.agente_nome.as_str())
        .collect();
    assert!(nomes_avaliados.contains("Filósofo"));
    assert!(nomes_avaliados.contains("Cético"));
    assert!(nomes_avaliados.contains("Pragmático"));
}

#[test]
fn menciona_agente_evita_colisao_de_prefixo_e_json_ignora_colchetes_posteriores() {
    let claude = ag("c1", "Claude", "desenvolvedor");
    let claude_opus = ag("c2", "Claude-Opus", "revisor_codigo");
    let p = Projeto {
        id: "p1".into(),
        nome: "Estação".into(),
        agentes: vec!["c1".into(), "c2".into()],
        ..Projeto::default()
    };
    let dest = destinos_chat_geral(
        &p,
        &[claude.clone(), claude_opus.clone()],
        "Fale com @Claude-Opus apenas",
    );
    let ids: Vec<_> = dest.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(ids, ["c2"]);
    assert!(super::execucao::menciona_agente(
        "Olá @Claude, tudo bem?",
        "Claude"
    ));

    let mut e = Estado {
        agentes: vec![claude],
        projetos: vec![p],
        ..Estado::default()
    };
    let mut resp = "Síntese.\nAVALIACAO_JSON: [{\"agente\":\"Claude\",\"clareza\":8,\"fundamentacao\":9,\"colaboracao\":8,\"pontos_fortes\":\"Objetivo\",\"melhorar\":\"Detalhar testes\"}]\n[Nota extra fora do JSON]".to_owned();
    let qtd = registrar_avaliacoes_mediador(&mut e, "p1", "m99", &mut resp, false);
    assert_eq!(qtd, 1);
    assert!(resp.contains("Pontuação Interna do Mediador"));
    assert!(!resp.contains("AVALIACAO_JSON"));
    assert!(!resp.contains("[Nota extra fora do JSON]"));
}

#[test]
fn localizar_binario_e_codex_home_resolvem_caminhos_nativos() {
    let dir = tempfile::tempdir().unwrap();
    let fake_codex = dir
        .path()
        .join(if cfg!(windows) { "codex.exe" } else { "codex" });
    std::fs::write(&fake_codex, b"").unwrap();
    assert_eq!(
        super::processo::localizar_binario(&fake_codex.to_string_lossy()),
        Some(fake_codex)
    );
    assert!(super::processo::cli_encontrada(&format!(
        "\"{}\" exec -",
        dir.path()
            .join(if cfg!(windows) { "codex.exe" } else { "codex" })
            .display()
    )));
    assert!(!super::processo::codex_home_dir().as_os_str().is_empty());
}

#[tokio::test]
#[allow(clippy::disallowed_methods)]
async fn memorias_exportar_inspecionar_excluir_e_importar_funcionam() {
    use ai_memory_core::{ActorContext, PagePath, Tier};
    use ai_memory_store::Store;
    use ai_memory_wiki::{Wiki, WritePageRequest};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    assert!(super::memoria::parse_escopo("default/meu-proj").is_ok());
    assert!(super::memoria::parse_escopo("sem-barra").is_err());
    assert!(super::memoria::parse_escopo("a/b/c").is_err());
    assert!(super::memoria::parse_escopo("../escape").is_err());

    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let wiki = Wiki::new(tmp.path(), store.writer.clone()).unwrap();

    let ws_id = wiki
        .writer()
        .get_or_create_workspace("default")
        .await
        .unwrap();
    let p_alpha = wiki
        .writer()
        .get_or_create_project(ws_id, "alpha", Some("/tmp/alpha".into()))
        .await
        .unwrap();
    let p_beta = wiki
        .writer()
        .get_or_create_project(ws_id, "beta", Some("/tmp/beta".into()))
        .await
        .unwrap();
    let p_global = wiki
        .writer()
        .get_or_create_project(ws_id, "_global", None)
        .await
        .unwrap();

    wiki.write_page(WritePageRequest {
        workspace_id: ws_id,
        project_id: p_alpha,
        path: PagePath::new("decisions/arquitetura.md").unwrap(),
        frontmatter: serde_json::json!({ "kind": "decision", "tags": ["canonical"] }),
        body: "Decisão Alpha preservada.".into(),
        tier: Tier::Semantic,
        pinned: true,
        title: Some("Arquitetura Alpha".into()),
        admission_ctx: None,
        author_id: None,
        evidence: Vec::new(),
        actor: ActorContext::anonymous(),
    })
    .await
    .unwrap();
    wiki.write_page(WritePageRequest {
        workspace_id: ws_id,
        project_id: p_beta,
        path: PagePath::new("_rules/padrao.md").unwrap(),
        frontmatter: serde_json::json!({
            "kind": "rule",
            "entities": ["Rust"],
            "relations": {"fixes": ["default/alpha:decisions/arquitetura.md"]},
            "abstract": "Aprendizado Beta"
        }),
        body: "Regra Beta original.".into(),
        tier: Tier::Procedural,
        pinned: false,
        title: Some("Regra Beta".into()),
        admission_ctx: None,
        author_id: None,
        evidence: Vec::new(),
        actor: ActorContext::anonymous(),
    })
    .await
    .unwrap();
    wiki.write_page(WritePageRequest {
        workspace_id: ws_id,
        project_id: p_global,
        path: PagePath::new("preferencias.md").unwrap(),
        frontmatter: serde_json::Value::Null,
        body: "Idioma português.".into(),
        tier: Tier::Semantic,
        pinned: false,
        title: Some("Preferências Globais".into()),
        admission_ctx: None,
        author_id: None,
        evidence: Vec::new(),
        actor: ActorContext::anonymous(),
    })
    .await
    .unwrap();

    let state = Arc::new(crate::WebState::new(store.reader.clone(), wiki));
    super::estado::estacao(&state)
        .mudar(|e| {
            e.projetos.push(Projeto {
                id: "proj-beta".into(),
                nome: "Projeto Beta".into(),
                memoria: "default/beta".into(),
                ..Projeto::default()
            });
            Ok(())
        })
        .await
        .unwrap();

    let app = crate::localization::apply(
        axum::Router::new()
            .route(
                "/estacao/api/memorias/inspecionar",
                axum::routing::get(super::memoria::api_inspecionar_memoria),
            )
            .route(
                "/estacao/api/memorias/exportar",
                axum::routing::post(super::memoria::api_exportar_memorias),
            )
            .route(
                "/estacao/api/memorias/importar",
                axum::routing::post(super::memoria::api_importar_memorias),
            )
            .with_state(state.clone()),
    );

    // 1. Inspecionar individualmente
    let resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/estacao/api/memorias/inspecionar?escopo=default%2Falpha")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp.status(), StatusCode::OK);
    let body_bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let inspecao: serde_json::Value = serde_json::from_slice(&body_bytes).unwrap();
    assert_eq!(inspecao["total_paginas"], 1);
    assert_eq!(inspecao["paginas"][0]["title"], "Arquitetura Alpha");
    assert_eq!(inspecao["paginas"][0]["body"], "Decisão Alpha preservada.");

    // 2. Segurança CSRF / X-Estacao-UI obrigatória na exportação
    let sem_csrf = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/estacao/api/memorias/exportar")
                .header("content-type", "application/json")
                .body(Body::from(r#"{"escopos":["default/alpha"]}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(sem_csrf.status(), StatusCode::FORBIDDEN);

    // 3. Exportar seleção total (alpha + beta + global)
    let exp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/estacao/api/memorias/exportar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(
                    r#"{"escopos":["default/alpha","default/beta","default/_global"]}"#,
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(exp_resp.status(), StatusCode::OK);
    let exp_bytes = axum::body::to_bytes(exp_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let pacote: serde_json::Value = serde_json::from_slice(&exp_bytes).unwrap();
    assert_eq!(pacote["formato"], "estacao-ai-memoria-v1");
    assert_eq!(pacote["projetos"].as_array().unwrap().len(), 3);

    // A second, empty data directory models another computer. The canonical
    // metadata must rebuild the entity index and cross-project knowledge graph.
    let destino = tempfile::tempdir().unwrap();
    let store_destino = Store::open(destino.path()).unwrap();
    let wiki_destino = Wiki::new(destino.path(), store_destino.writer.clone()).unwrap();
    let state_destino = Arc::new(crate::WebState::new(
        store_destino.reader.clone(),
        wiki_destino,
    ));
    let app_destino = crate::localization::apply(
        axum::Router::new()
            .route(
                "/importar",
                axum::routing::post(super::memoria::api_importar_memorias),
            )
            .with_state(state_destino),
    );
    let mut transferencia = pacote.clone();
    transferencia["projetos"].as_array_mut().unwrap().reverse();
    let importado = app_destino
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/importar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(
                    serde_json::json!({"pacote": transferencia}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(importado.status(), StatusCode::OK);
    store_destino
        .reader
        .with_conn(|conn| {
            let entidades: i64 = conn.query_row(
                "SELECT COUNT(*) FROM entities WHERE name = 'rust'",
                [],
                |r| r.get(0),
            )?;
            let relacoes: i64 = conn.query_row(
                "SELECT COUNT(*) FROM links WHERE link_type='fixes' AND to_page_id IS NOT NULL",
                [],
                |r| r.get(0),
            )?;
            let paginas: i64 =
                conn.query_row("SELECT COUNT(*) FROM pages WHERE is_latest=1", [], |r| {
                    r.get(0)
                })?;
            assert_eq!((entidades, relacoes, paginas), (1, 1, 3));
            Ok(())
        })
        .await
        .unwrap();

    // An invalid second page cannot leave the first page partially imported.
    let falha = app.clone().oneshot(
        Request::builder().method("POST").uri("/estacao/api/memorias/importar")
            .header("content-type", "application/json").header("x-estacao-ui", "1")
            .body(Body::from(serde_json::json!({
                "pacote": {
                    "versao": 1, "formato": "estacao-ai-memoria-v1",
                    "projetos": [{"escopo": "default/alpha", "paginas": [
                        {"path": "notes/nao-gravar.md", "body": "Não deve ficar parcialmente salvo."},
                        {"path": "notes/invalida.md", "frontmatter": {"entities": "invalido"}}
                    ]}]
                }
            }).to_string())).unwrap(),
    ).await.unwrap();
    assert_eq!(falha.status(), StatusCode::INTERNAL_SERVER_ERROR);
    store
        .reader
        .with_conn(|conn| {
            let gravadas: i64 = conn.query_row(
                "SELECT COUNT(*) FROM pages WHERE path='notes/nao-gravar.md'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(gravadas, 0);
            Ok(())
        })
        .await
        .unwrap();

    // 4. Excluir recusa global e remove projeto + desvincula Projeto Beta
    let err_global = super::memoria::excluir_memoria(
        &state,
        super::estado::estacao(&state),
        "default/_global",
        None,
        ActorContext::anonymous(),
    )
    .await
    .unwrap_err();
    assert!(err_global.contains("global"));

    let ok_del = super::memoria::excluir_memoria(
        &state,
        super::estado::estacao(&state),
        "default/beta",
        None,
        ActorContext::anonymous(),
    )
    .await
    .unwrap();
    assert!(ok_del.unwrap().contains("default/beta"));

    {
        let est_ref = super::estado::estacao(&state);
        let e = est_ref.estado.lock().await;
        assert_eq!(e.projetos[0].memoria, "");
    }
    let resp_404 = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/estacao/api/memorias/inspecionar?escopo=default%2Fbeta")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_404.status(), StatusCode::NOT_FOUND);

    // 5. Reimportar seletivamente apenas default/beta a partir do pacote exportado
    let imp_req = serde_json::json!({
        "pacote": pacote,
        "selecionar": ["default/beta"],
        "modo": "mesclar"
    });
    let imp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/estacao/api/memorias/importar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(imp_req.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(imp_resp.status(), StatusCode::OK);
    let imp_bytes = axum::body::to_bytes(imp_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let imp_res: serde_json::Value = serde_json::from_slice(&imp_bytes).unwrap();
    assert_eq!(imp_res["projetos_importados"], 1);
    assert_eq!(imp_res["paginas_importadas"], 1);

    let resp_restaurada = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/estacao/api/memorias/inspecionar?escopo=default%2Fbeta")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_restaurada.status(), StatusCode::OK);
    let rest_json: serde_json::Value = serde_json::from_slice(
        &axum::body::to_bytes(resp_restaurada.into_body(), 1024 * 1024)
            .await
            .unwrap(),
    )
    .unwrap();
    assert_eq!(rest_json["paginas"][0]["body"], "Regra Beta original.");

    // 6. Substituir em default/_global é recusado
    let imp_global_sub = serde_json::json!({
        "pacote": pacote,
        "selecionar": ["default/_global"],
        "modo": "substituir"
    });
    let resp_sub_global = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/estacao/api/memorias/importar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(imp_global_sub.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resp_sub_global.status(), StatusCode::BAD_REQUEST);
}

#[tokio::test]
#[allow(clippy::disallowed_methods)]
async fn memorias_resumo_tudo_revisao_e_substituir_seguro() {
    use ai_memory_core::{ActorContext, PagePath, Tier};
    use ai_memory_store::{
        AutoImproveProposalOperation, NewAutoImproveProposal, StageAutoImproveRun, Store,
    };
    use ai_memory_wiki::{Wiki, WritePageRequest};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use tower::ServiceExt;

    let tmp = tempfile::tempdir().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let wiki = Wiki::new(tmp.path(), store.writer.clone()).unwrap();

    let ws_id = store
        .writer
        .get_or_create_workspace("default")
        .await
        .unwrap();
    let p_alpha = store
        .writer
        .get_or_create_project(ws_id, "alpha", Some("/tmp/alpha".into()))
        .await
        .unwrap();

    wiki.write_page(WritePageRequest {
        workspace_id: ws_id,
        project_id: p_alpha,
        path: PagePath::new("decisions/grafo.md").unwrap(),
        frontmatter: serde_json::json!({
            "kind": "decision",
            "entities": ["Tokio"],
            "abstract": "Base assíncrona"
        }),
        body: "Usar Tokio como runtime.".into(),
        tier: Tier::Semantic,
        pinned: true,
        title: Some("Runtime Alpha".into()),
        admission_ctx: None,
        author_id: None,
        evidence: Vec::new(),
        actor: ActorContext::anonymous(),
    })
    .await
    .unwrap();

    store
        .writer
        .stage_auto_improve_run(StageAutoImproveRun {
            workspace_id: ws_id,
            project_id: p_alpha,
            session_id: None,
            provider: Some("codex".into()),
            model: Some("gpt-5".into()),
            summary: Some("Revisão pendente".into()),
            warnings_json: serde_json::json!([]),
            rejected_candidates_json: serde_json::json!([]),
            config_json: serde_json::json!({"mode": "stage"}),
            proposal_actor: ActorContext {
                agent: Some("auto_improve".into()),
                ..ActorContext::default()
            },
            proposals: vec![NewAutoImproveProposal {
                operation: AutoImproveProposalOperation::Create,
                target_path: PagePath::new("notes/licao-nova.md").unwrap(),
                kind: "note".into(),
                title: "Lição Pendente".into(),
                confidence: 0.92,
                rationale: "Aprendizado importante".into(),
                evidence_json: serde_json::json!([]),
                body_markdown: "# Lição Pendente\n\nConteúdo proposto.".into(),
                artifact_sha256: None,
                edit_mode: None,
                patch_json: None,
                expected_base_body_sha256: None,
            }],
        })
        .await
        .unwrap();

    let state = Arc::new(crate::WebState::new(store.reader.clone(), wiki));
    let app = crate::localization::apply(
        axum::Router::new()
            .route(
                "/estacao/api/memorias/resumo",
                axum::routing::get(super::memoria::api_resumo_memorias),
            )
            .route(
                "/estacao/api/memorias/exportar",
                axum::routing::post(super::memoria::api_exportar_memorias),
            )
            .route(
                "/estacao/api/memorias/importar",
                axum::routing::post(super::memoria::api_importar_memorias),
            )
            .with_state(state.clone()),
    );

    let resumo_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/estacao/api/memorias/resumo")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(resumo_resp.status(), StatusCode::OK);
    let resumo_bytes = axum::body::to_bytes(resumo_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let resumo: serde_json::Value = serde_json::from_slice(&resumo_bytes).unwrap();
    assert_eq!(resumo["total_revisoes_pendentes"], 1);
    assert!(resumo["total_entidades"].as_u64().unwrap_or(0) >= 1);

    // Exportar tudo com 1 clique
    let exp_resp = app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/estacao/api/memorias/exportar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(r#"{"tudo":true}"#))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(exp_resp.status(), StatusCode::OK);
    let exp_bytes = axum::body::to_bytes(exp_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let pacote: serde_json::Value = serde_json::from_slice(&exp_bytes).unwrap();
    assert_eq!(pacote["resumo"]["revisoes_pendentes"], 1);
    assert_eq!(
        pacote["projetos"][0]["revisoes_aprendizado"]
            .as_array()
            .unwrap()
            .len(),
        1
    );

    // Importar em outro computador e confirmar revisão de aprendizado + entidades preservadas
    let destino = tempfile::tempdir().unwrap();
    let store_dest = Store::open(destino.path()).unwrap();
    let wiki_dest = Wiki::new(destino.path(), store_dest.writer.clone()).unwrap();
    let state_dest = Arc::new(crate::WebState::new(store_dest.reader.clone(), wiki_dest));
    let app_dest = crate::localization::apply(
        axum::Router::new()
            .route(
                "/importar",
                axum::routing::post(super::memoria::api_importar_memorias),
            )
            .with_state(state_dest),
    );
    let imp_resp = app_dest
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/importar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(
                    serde_json::json!({"pacote": pacote}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(imp_resp.status(), StatusCode::OK);
    let imp_bytes = axum::body::to_bytes(imp_resp.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let imp_json: serde_json::Value = serde_json::from_slice(&imp_bytes).unwrap();
    assert_eq!(imp_json["revisoes_importadas"], 1);
    store_dest
        .reader
        .with_conn(|conn| {
            let prop_cnt: i64 = conn.query_row(
                "SELECT COUNT(*) FROM auto_improve_proposals WHERE status = 'pending'",
                [],
                |r| r.get(0),
            )?;
            let ent_cnt: i64 = conn.query_row(
                "SELECT COUNT(*) FROM entities WHERE name = 'tokio'",
                [],
                |r| r.get(0),
            )?;
            assert_eq!((prop_cnt, ent_cnt), (1, 1));
            Ok(())
        })
        .await
        .unwrap();

    // modo=substituir com frontmatter inválido NÃO pode apagar dados existentes antes de falhar.
    let fail_sub = app
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/estacao/api/memorias/importar")
                .header("content-type", "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(
                    serde_json::json!({
                        "modo": "substituir",
                        "pacote": {
                            "versao": 1,
                            "formato": "estacao-ai-memoria-v1",
                            "projetos": [{
                                "escopo": "default/alpha",
                                "paginas": [{
                                    "path": "notes/invalida.md",
                                    "frontmatter": {"entities": "invalido"}
                                }]
                            }]
                        }
                    })
                    .to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(fail_sub.status(), StatusCode::BAD_REQUEST);
    store
        .reader
        .with_conn(|conn| {
            let preservadas: i64 = conn.query_row(
                "SELECT COUNT(*) FROM pages WHERE path='decisions/grafo.md' AND is_latest=1",
                [],
                |r| r.get(0),
            )?;
            assert_eq!(preservadas, 1);
            Ok(())
        })
        .await
        .unwrap();
}

mod slow_memoria {
    #[tokio::test]
    async fn exportacao_com_mais_de_dez_mil_paginas_nao_trunca() {
        use ai_memory_core::{PagePath, Tier};
        use ai_memory_store::Store;
        use ai_memory_wiki::Wiki;
        use axum::{
            body::Body,
            http::{Request, StatusCode},
        };
        use std::sync::Arc;
        use tower::ServiceExt;

        let tmp = tempfile::tempdir().unwrap();
        let store = Store::open(tmp.path()).unwrap();
        let wiki = Wiki::new(tmp.path(), store.writer.clone()).unwrap();
        let ws_id = store
            .writer
            .get_or_create_workspace("default")
            .await
            .unwrap();
        let p_alpha = store
            .writer
            .get_or_create_project(ws_id, "alpha", None)
            .await
            .unwrap();
        let state = Arc::new(crate::WebState::new(store.reader.clone(), wiki));
        let app = crate::localization::apply(
            axum::Router::new()
                .route(
                    "/estacao/api/memorias/exportar",
                    axum::routing::post(crate::estacao::memoria::api_exportar_memorias),
                )
                .with_state(state),
        );
        // More than the previous export ceiling must round-trip without truncation.
        let paginas = (0..10_001)
            .map(|n| ai_memory_core::NewPage {
                workspace_id: ws_id,
                project_id: p_alpha,
                path: PagePath::new(format!("notes/aprendizado-{n}.md")).unwrap(),
                title: format!("Aprendizado {n}"),
                body: "Conhecimento preservado.".into(),
                tier: Tier::Semantic,
                frontmatter_json: serde_json::Value::Null,
                pinned: false,
                links: Vec::new(),
                author_id: None,
                expires_at: None,
                entities: Vec::new(),
                evidence: Vec::new(),
            })
            .collect();
        store.writer.upsert_pages_batch(paginas).await.unwrap();
        let exportacao = app
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/estacao/api/memorias/exportar")
                    .header("content-type", "application/json")
                    .header("x-estacao-ui", "1")
                    .body(Body::from(r#"{"escopos":["default/alpha"]}"#))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(exportacao.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(exportacao.into_body(), 16 * 1024 * 1024)
            .await
            .unwrap();
        let completo: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(
            completo["projetos"][0]["paginas"].as_array().unwrap().len(),
            10_001
        );
    }
}

struct MockLlmKernel {
    nome: &'static str,
    modelo: &'static str,
    falhar: bool,
    pasta_target: Option<std::path::PathBuf>,
}

#[async_trait::async_trait]
impl ai_memory_llm::LlmProvider for MockLlmKernel {
    fn name(&self) -> &'static str {
        self.nome
    }

    fn model(&self) -> &str {
        self.modelo
    }

    async fn complete(
        &self,
        request: ai_memory_llm::ChatRequest,
    ) -> ai_memory_llm::LlmResult<ai_memory_llm::ChatResponse> {
        if self.falhar {
            return Err(ai_memory_llm::LlmError::Provider {
                status: 503,
                body: "modelo lento/indisponivel".into(),
                retry_after: None,
            });
        }
        let prompt = request
            .messages
            .last()
            .map(|m| m.content.as_str())
            .unwrap_or("");
        let texto = if prompt.contains("unificando:") {
            r#"{"nome_canonico":"Transporte AIPF","resumo":"Rotas e frete unificados","confianca":0.97}"#.to_owned()
        } else if prompt.contains("agrupe APENAS") {
            serde_json::json!({
                "grupos": [{
                    "origens": ["c1", "c2", "c3"],
                    "nome_canonico": "Transporte AIPF",
                    "resumo": "Consolidação de fretes, rotas e tabelas do transporte AIPF.",
                    "aprendizados": ["Centralizar cálculo de frete AIPF em um helper único"]
                }]
            })
            .to_string()
        } else if prompt.contains("Nova mensagem do usuário:") {
            let confirmar = prompt.contains("Nova mensagem do usuário: Organizar scripts");
            serde_json::json!({
                "resposta": "O núcleo analisou o projeto.",
                "confirmacao": if confirmar { "Posso criar o plano?" } else { "" },
                "acoes": [{"arquivo":"plano.txt","criar":"Plano de entrega"}]
            })
            .to_string()
        } else if prompt.contains("Proponha otimizações concretas") {
            let _ = &self.pasta_target;
            serde_json::json!({
                    "resumo": "Extraiu bloco duplicado de cálculo de frete AIPF em helper único.",
                    "acoes": [{
                        "arquivo": "rotas.rs",
                        "buscar": "let taxa = peso * 2;\nlet seguro = peso + 10;\nlet total = taxa + seguro;",
                        "substituir": "let total = calcular_frete_base(peso);",
                        "motivo": "Eliminou repetição do cálculo de frete"
                    }],
                    "aprendizados": [{
                        "categoria": "concepts",
                        "titulo": "Padrão unificado de cálculo de frete AIPF",
                        "conteudo": "Extrair calcular_frete_base evita divergência entre rotas."
                    }]
                })
                .to_string()
        } else {
            "ok".into()
        };
        Ok(ai_memory_llm::ChatResponse {
            text: texto,
            usage: Some(ai_memory_llm::Usage {
                input_tokens: 120,
                output_tokens: 90,
            }),
            model: self.modelo.to_owned(),
        })
    }

    async fn complete_structured_raw(
        &self,
        request: ai_memory_llm::ChatRequest,
        _schema: serde_json::Value,
    ) -> ai_memory_llm::LlmResult<serde_json::Value> {
        let r = self.complete(request).await?;
        Ok(serde_json::json!({ "text": r.text }))
    }
}

#[tokio::test]
async fn kernel_lua_unifica_projetos_otimiza_repeticoes_e_auto_substitui_llm() {
    let tmp = tempfile::TempDir::new().unwrap();
    let pasta_proj = tmp.path().join("repo-transporte-aipf");
    std::fs::create_dir_all(&pasta_proj).unwrap();
    // Código com bloco repetido (>= 2 ocorrências de janela de 3 linhas)
    let arquivo_rs = pasta_proj.join("rotas.rs");
    std::fs::write(
        &arquivo_rs,
        "fn rota_a(peso: i32) -> i32 {\n\
             let taxa = peso * 2;\n\
             let seguro = peso + 10;\n\
             let total = taxa + seguro;\n\
             total\n\
             }\n\
             fn rota_b(peso: i32) -> i32 {\n\
             let taxa = peso * 2;\n\
             let seguro = peso + 10;\n\
             let total = taxa + seguro;\n\
             total + 5\n\
             }\n",
    )
    .unwrap();

    let store = ai_memory_store::Store::open(tmp.path()).unwrap();
    let wiki = ai_memory_wiki::Wiki::new(tmp.path(), store.writer.clone()).unwrap();
    let state = Arc::new(crate::WebState::new(store.reader.clone(), wiki));

    // Configura 2 LLMs: a default falha/degrada e a segunda (override Dream/opus) assume!
    let mut overrides = std::collections::HashMap::new();
    overrides.insert(
        ai_memory_llm::LlmWorkload::Dream,
        Arc::new(MockLlmKernel {
            nome: "anthropic",
            modelo: "claude-opus-4-6",
            falhar: false,
            pasta_target: Some(pasta_proj.clone()),
        }) as Arc<dyn ai_memory_llm::LlmProvider>,
    );
    state.attach_llm_providers(ai_memory_llm::LlmProviders {
        default: Some(Arc::new(MockLlmKernel {
            nome: "openai",
            modelo: "gpt-4o-mini",
            falhar: true,
            pasta_target: None,
        })),
        overrides,
    });

    // Cria 3 chats fragmentados sobre "transporte aipf" (um com a pasta do código)
    super::estado::estacao(&state)
        .mudar(|e| {
            e.ferramentas_desativadas = [
                "codex",
                "claude",
                "antigravity-cli",
                "gemini",
                "opencode",
                "pi",
                "ollama",
            ]
            .map(String::from)
            .to_vec();
            e.kernel_config.llm_ativa = Some(super::estado::ModeloLlmGeral {
                chave: "api:openai:gpt-4o-mini".into(),
                origem: "api".into(),
                fornecedor: "openai".into(),
                modelo: "gpt-4o-mini".into(),
                rotulo: "OpenAI mini".into(),
                comando: String::new(),
            });
            e.projetos.push(Projeto {
                id: "c1".into(),
                nome: "Chat 1 transporte aipf".into(),
                pasta: pasta_proj.to_string_lossy().into_owned(),
                memoria: "default/chat-transporte-1".into(),
                eh_chat: true,
                ..Default::default()
            });
            e.projetos.push(Projeto {
                id: "c2".into(),
                nome: "Frete transporte AIPF".into(),
                memoria: "default/frete-aipf".into(),
                eh_chat: true,
                ..Default::default()
            });
            e.projetos.push(Projeto {
                id: "c3".into(),
                nome: "Rotas transporte aipf".into(),
                eh_chat: true,
                ..Default::default()
            });
            e.mensagens.push(Mensagem {
                id: "m1".into(),
                projeto: "c1".into(),
                canal: "geral".into(),
                autor: "voce".into(),
                texto: "Calcular frete do transporte aipf".into(),
                em: 10,
                estado: "ok".into(),
            });
            e.mensagens.push(Mensagem {
                id: "m2".into(),
                projeto: "c2".into(),
                canal: "geral".into(),
                autor: "voce".into(),
                texto: "Repetimos o cálculo de frete AIPF em duas rotas".into(),
                em: 20,
                estado: "ok".into(),
            });
            Ok(())
        })
        .await
        .unwrap();

    let res = super::kernel_lua::executar_ciclo_kernel(
        Arc::clone(&state),
        super::kernel_lua::OpcoesCicloKernel {
            calibrar: true,
            forcar_otimizacao: false,
            projeto_id: String::new(),
            max_otimizacoes: Some(2),
        },
    )
    .await
    .unwrap();

    assert_eq!(res["ok"], serde_json::json!(true));
    let estado_final = super::estado::estacao(&state).estado.lock().await.clone();

    // 1) Auto-substituição saiu de gpt-4o-mini para claude-opus-4-6
    assert_eq!(
        estado_final
            .kernel_config
            .llm_ativa
            .as_ref()
            .map(|m| m.chave.as_str()),
        Some("api:anthropic:claude-opus-4-6")
    );
    assert!(!estado_final.llm_trocas.is_empty());

    // 2) Unificou os 3 contextos em 1 único projeto canônico "Transporte AIPF"
    assert_eq!(estado_final.projetos.len(), 1);
    assert_eq!(estado_final.projetos[0].nome, "Transporte AIPF");
    assert!(!estado_final.projetos[0].eh_chat);
    assert!(estado_final.projetos[0].unificado_de.len() >= 2);
    assert!(
        estado_final
            .mensagens
            .iter()
            .any(|m| m.texto.contains("Calcular frete"))
    );

    // 3) Otimizou diretamente o arquivo no disco e gerou relatório + aprendizado na wiki
    let conteudo_pos = std::fs::read_to_string(&arquivo_rs).unwrap();
    assert!(conteudo_pos.contains("calcular_frete_base(peso)"));
    assert!(
        estado_final
            .kernel_relatorios
            .iter()
            .any(|r| r.tipo == "unificacao")
    );
    assert!(
        estado_final
            .kernel_relatorios
            .iter()
            .any(|r| r.tipo == "otimizacao")
    );
    let paginas_wiki = store
        .reader
        .list_pages("default", "transporte-aipf")
        .await
        .unwrap();
    assert!(!paginas_wiki.is_empty());
}

#[tokio::test]
async fn kernel_lua_sandbox_bloqueia_io_e_protege_traversal_de_arquivo() {
    let tmp = tempfile::TempDir::new().unwrap();
    let store = ai_memory_store::Store::open(tmp.path()).unwrap();
    let wiki = ai_memory_wiki::Wiki::new(tmp.path(), store.writer.clone()).unwrap();
    let state = Arc::new(crate::WebState::new(store.reader.clone(), wiki));

    // Escreve script Lua malicioso tentando acessar io.open / os.execute
    let est = super::estado::estacao(&state);
    std::fs::create_dir_all(&est.dir).unwrap();
    std::fs::write(
        est.dir.join("kernel.lua"),
        "function kernel_ciclo()\n  return io.open('/etc/passwd', 'r')\nend\n",
    )
    .unwrap();

    let err = super::kernel_lua::executar_ciclo_kernel(Arc::clone(&state), Default::default())
        .await
        .unwrap_err();
    assert!(
        err.contains("io") || err.contains("nil"),
        "sandbox deve negar io: {err}"
    );

    // Orçamento esgotado bloqueia chamada de LLM
    est.mudar(|e| {
        e.kernel_config.orcamento_tokens_ciclo = 500;
        e.kernel_config.orcamento_tokens_dia = 500;
        e.kernel_config.tokens_hoje = 500;
        super::llm_geral::normalizar_dia_orcamento(&mut e.kernel_config);
        e.kernel_config.tokens_hoje = 500;
        Ok(())
    })
    .await
    .unwrap();
    let mut gasto = 0u64;
    let erro_orc = super::llm_geral::chamar_llm_geral(
        &state,
        None,
        "oi",
        "",
        super::llm_geral::UsoNucleo::Otimizacao,
        &mut gasto,
    )
    .await
    .err()
    .unwrap();
    assert!(erro_orc.contains("Orçamento"));
}

#[tokio::test]
async fn nucleo_respeita_o_projeto_a_primeira_mensagem_e_a_confirmacao() {
    let tmp = tempfile::tempdir().unwrap();
    let store = ai_memory_store::Store::open(tmp.path()).unwrap();
    let wiki = ai_memory_wiki::Wiki::new(tmp.path(), store.writer.clone()).unwrap();
    let state = Arc::new(crate::WebState::new(store.reader.clone(), wiki));
    state.attach_llm_providers(ai_memory_llm::LlmProviders {
        default: Some(Arc::new(MockLlmKernel {
            nome: "mock",
            modelo: "opus",
            falhar: false,
            pasta_target: None,
        })),
        overrides: Default::default(),
    });
    let est = super::estado::estacao(&state);
    let pasta = tmp.path().join("repo");
    std::fs::create_dir(&pasta).unwrap();
    est.mudar(|e| {
        e.ferramentas_desativadas = [
            "codex",
            "claude",
            "antigravity-cli",
            "gemini",
            "opencode",
            "pi",
            "ollama",
        ]
        .map(String::from)
        .to_vec();
        e.projetos.push(Projeto {
            id: "solo".into(),
            nome: "Solo".into(),
            pasta: pasta.display().to_string(),
            ..Default::default()
        });
        e.projetos.push(Projeto {
            id: "outro".into(),
            nome: "Outro".into(),
            ..Default::default()
        });
        Ok(())
    })
    .await
    .unwrap();

    let script = est.dir.join("projetos/solo/kernel.lua");
    ai_memory_wiki::write_atomic(&script, br#"function kernel_ciclo()
        return {projetos = estacao.listar_contextos().projetos, pode_unificar = estacao.unificar_projetos ~= nil}
    end"#).unwrap();
    let resultado = super::kernel_lua::executar_ciclo_kernel(
        Arc::clone(&state),
        super::kernel_lua::OpcoesCicloKernel {
            projeto_id: "solo".into(),
            ..Default::default()
        },
    )
    .await
    .unwrap();
    assert_eq!(resultado["pode_unificar"], false);
    assert_eq!(resultado["projetos"].as_array().unwrap().len(), 1);
    assert_eq!(resultado["projetos"][0]["id"], "solo");
    for (texto, status) in [
        ("Organizar scripts de entrega", "aguardando_confirmacao"),
        ("Sim, crie o plano", "ok"),
    ] {
        super::execucao::enviar(
            &state,
            Arc::clone(&est),
            "solo".into(),
            "nucleo".into(),
            texto.into(),
        )
        .await
        .unwrap();
        tokio::time::timeout(std::time::Duration::from_secs(10), async {
            loop {
                if est
                    .estado
                    .lock()
                    .await
                    .mensagens
                    .last()
                    .is_some_and(|m| m.estado != "pensando")
                {
                    break;
                }
                tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let e = est.estado.lock().await;
        let p = e.projeto("solo").unwrap();
        assert_eq!(p.objetivo_inicial, "Organizar scripts de entrega");
        assert_eq!(e.mensagens.last().unwrap().estado, status);
        assert_eq!(pasta.join("plano.txt").exists(), status == "ok");
        assert_eq!(e.projeto("outro").unwrap().nucleo.tokens_hoje, 0);
        assert_eq!(e.kernel_config.tokens_hoje, 0);
    }
}
