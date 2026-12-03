//! Estação-ai: agentes cadastrados à mão, projetos, tarefas, chats e consumo.
//!
//! Tudo fica em `<data_dir>/estacao/estado.json`. Os agentes são CLIs locais
//! (claude, codex, gemini…) executadas na pasta do projeto, então os hooks de
//! memória já instalados registram cada execução na memória do projeto.
//!
//! shortcut: o estado inteiro é regravado em JSON a cada mudança; serve para um
//! operador local, migrar para SQLite se os chats passarem de alguns MB.

mod atualizacao;
mod catalogo;
mod consumo;
pub(crate) mod estado;
mod execucao;
mod http;
mod memoria;
pub(crate) mod nostr;
mod processo;
mod terminal;
#[cfg(test)]
mod testes;
mod youtube;

pub(crate) use atualizacao::{api_aplicar_atualizacao, api_atualizacao};
pub use atualizacao::{
    limpar_arquivos_por_prefixo, limpar_residuos_versoes_antigas_no_diretorio,
    remover_binarios_sombra_usuario,
};
pub(crate) use catalogo::api_catalogo;
pub(crate) use consumo::api_consumo;
pub(crate) use http::{
    api_acao, api_estado, pagina_agentes, pagina_chat, pagina_consumo, pagina_projeto,
    pagina_projetos, pagina_terminal,
};
pub(crate) use memoria::{
    api_contexto, api_estante, api_exportar_memorias, api_importar_memorias,
    api_inspecionar_memoria, api_resumo_memorias,
};
pub(crate) use terminal::{
    api_terminais_abrir, api_terminais_entrada, api_terminais_fechar, api_terminais_listar,
    api_terminais_redimensionar, api_terminais_renomear, api_terminais_stream, api_terminal,
};
pub(crate) use youtube::api_youtube;
