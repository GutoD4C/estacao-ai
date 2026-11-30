//! Testes das rotas HTTP do núcleo autônomo `.lua` (`/estacao/api/kernel*`).

use ai_memory_store::Store;
use ai_memory_web::router;
use ai_memory_wiki::Wiki;
use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use serde_json::{Value, json};
use tempfile::TempDir;
use tower::ServiceExt;

#[tokio::test]
async fn rotas_kernel_lua_validam_sintaxe_configuram_e_executam_ciclo() {
    let _trava = super::estacao_acoes::TRAVA.lock().await;
    let tmp = TempDir::new().unwrap();
    let store = Store::open(tmp.path()).unwrap();
    let wiki = Wiki::new(tmp.path(), store.writer.clone()).unwrap();
    let app =
        super::estacao_acoes::com_login_nostr(router(store.reader.clone(), wiki), tmp.path()).await;

    // 1. Lê estado inicial do kernel
    let r_get = app
        .clone()
        .oneshot(
            Request::get("/estacao/api/kernel")
                .header("x-estacao-ui", "1")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_get.status(), StatusCode::OK);
    let body_get = axum::body::to_bytes(r_get.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let v_get: Value = serde_json::from_slice(&body_get).unwrap();
    assert!(
        v_get["script_lua"]
            .as_str()
            .unwrap()
            .contains("function kernel_ciclo")
    );

    // 2. Rejeita Lua com erro de sintaxe
    let r_bad = app
        .clone()
        .oneshot(
            Request::post("/estacao/api/kernel/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(
                    serde_json::to_vec(&json!({ "script_lua": "function (" })).unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_bad.status(), StatusCode::BAD_REQUEST);

    // 3. Salva configuração de orçamento e executa ciclo completo
    let r_cfg = app
        .clone()
        .oneshot(
            Request::post("/estacao/api/kernel/config")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(
                    serde_json::to_vec(&json!({
                        "ativo": true,
                        "orcamento_tokens_ciclo": 40000,
                        "restaurar_padrao": true
                    }))
                    .unwrap(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_cfg.status(), StatusCode::OK);

    let r_exec = app
        .clone()
        .oneshot(
            Request::post("/estacao/api/kernel/executar")
                .header(header::CONTENT_TYPE, "application/json")
                .header("x-estacao-ui", "1")
                .body(Body::from(b"{}".as_slice()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(r_exec.status(), StatusCode::OK);
    let body_exec = axum::body::to_bytes(r_exec.into_body(), 1024 * 1024)
        .await
        .unwrap();
    let v_exec: Value = serde_json::from_slice(&body_exec).unwrap();
    assert_eq!(v_exec["ok"], json!(true));
}
